//! Where counters live -- the daily statistics and the report rate limits: in Redis when
//! `REDIS_URL` names one, so that every replica shares them and a restart keeps them, else in
//! this process's memory. Redis failing never fails a request: the call is logged and the request
//! goes on as if the counter weren't there. A lost count or a skipped limit is better than players'
//! reports bouncing off a Redis hiccup.
//!
//! Besides counters the store keeps the per-person rows ([`crate::rows`]), whose writes are
//! merges done in one step, a few sets of strings (the owner's addresses) and strings kept whole
//! (the gem prices).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use parking_lot::Mutex;
use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use tracing::warn;

use crate::rows::{InstallDay, SiteDay, Uninstalled, Visit};

/// A Redis call that takes longer counts as failed; a request never waits on Redis for more.
const REDIS_TIMEOUT: Duration = Duration::from_secs(2);

/// [`Store::admit`] in Redis: one script, so that no other request's count can land between the
/// check and the increment. Requests at once share one connection, and with separate calls each
/// would read the counts before any of them counted. KEYS are the counters; ARGV holds each one's
/// max and expiry (Unix seconds) in turn. When no counter is at its max -- the rule [`full`]
/// keeps -- it counts one against every counter. It answers 1 when it counted, else 0, followed
/// by the counts it found.
const ADMIT_SCRIPT: &str = r"
local answer = {0}
local open = true
for i, key in ipairs(KEYS) do
    local count = tonumber(redis.call('GET', key)) or 0
    answer[i + 1] = count
    if count >= tonumber(ARGV[2 * i - 1]) then
        open = false
    end
end
if open then
    for i, key in ipairs(KEYS) do
        redis.call('INCR', key)
        redis.call('EXPIREAT', key, ARGV[2 * i])
    end
    answer[1] = 1
end
return answer
";

/// [`Store::merge_usage`] in Redis, the rule of [`InstallDay::merged`]. KEYS[1] is the day's hash;
/// ARGV is the install's id, its report as a row in JSON, the hash's expiry (Unix seconds) and
/// the most rows the hash holds. An install the hash has no row for gets one only while it has
/// room. A row it can't read is written over. Answers 1 when the row is kept, 0 when the hash is
/// full.
const USAGE_SCRIPT: &str = r"
local row = cjson.decode(ARGV[2])
local old = redis.call('HGET', KEYS[1], ARGV[1])
local kept = nil
if old then
    local ok, decoded = pcall(cjson.decode, old)
    if ok and type(decoded) == 'table' then
        kept = decoded
    end
end
if kept then
    if kept.installed and kept.installed < row.installed then
        row.installed = kept.installed
    end
    if (kept.game_minutes or 0) > row.game_minutes then
        row.game_minutes = kept.game_minutes
    end
    for name, number in pairs(kept.counts or {}) do
        if number > (row.counts[name] or 0) then
            row.counts[name] = number
        end
    end
elseif not old and redis.call('HLEN', KEYS[1]) >= tonumber(ARGV[4]) then
    return 0
end
redis.call('HSET', KEYS[1], ARGV[1], cjson.encode(row))
redis.call('EXPIREAT', KEYS[1], ARGV[3])
return 1
";

/// [`Store::merge_visit`] in Redis, the rule of [`SiteDay::merged`]. KEYS[1] is the day's hash and
/// KEYS[2] the counter of the new rows the sender has made today; ARGV is the visitor's id, the
/// visit in JSON, the hash's expiry, the most rows the hash holds, the most new rows a sender may
/// make and the counter's expiry. A visitor the hash has no row for gets one only while the hash
/// has room and the sender has rows left. Answers 1 when the visit is kept, 0 when it is not.
const VISIT_SCRIPT: &str = r"
local visit = cjson.decode(ARGV[2])
local old = redis.call('HGET', KEYS[1], ARGV[1])
local kept = nil
if old then
    local ok, decoded = pcall(cjson.decode, old)
    if ok and type(decoded) == 'table' then
        kept = decoded
    end
end
if kept then
    local pages = kept.pages or 0
    visit.pages = pages + visit.pages
    if pages > 0 then
        visit.source = kept.source
    end
    if visit.lang == nil then
        visit.lang = kept.lang
    end
    visit.downloaded = visit.downloaded or kept.downloaded == true
    visit.new = visit.new or kept.new == true
elseif not old then
    if redis.call('HLEN', KEYS[1]) >= tonumber(ARGV[4]) then
        return 0
    end
    if (tonumber(redis.call('GET', KEYS[2])) or 0) >= tonumber(ARGV[5]) then
        return 0
    end
    redis.call('INCR', KEYS[2])
    redis.call('EXPIREAT', KEYS[2], ARGV[6])
end
if visit.lang == nil then
    visit.lang = 'en'
end
redis.call('HSET', KEYS[1], ARGV[1], cjson.encode(visit))
redis.call('EXPIREAT', KEYS[1], ARGV[3])
return 1
";

/// [`Store::put_uninstall`] in Redis. KEYS[1] is the day's hash; ARGV is the install's id, its row
/// in JSON, the hash's expiry and the most rows the hash holds. A second word of the same install
/// is written over the first. Answers 1 when the row is kept, 0 when the hash is full.
const UNINSTALL_SCRIPT: &str = r"
if redis.call('HEXISTS', KEYS[1], ARGV[1]) == 0
    and redis.call('HLEN', KEYS[1]) >= tonumber(ARGV[4]) then
    return 0
end
redis.call('HSET', KEYS[1], ARGV[1], ARGV[2])
redis.call('EXPIREAT', KEYS[1], ARGV[3])
return 1
";

/// How many fields one `HSCAN` step asks for.
const SCAN_STEP: usize = 1000;

pub enum Store {
    /// Boxed: the memory's tables would make every `Store` as large as they are.
    Memory(Box<Mutex<Memory>>),
    Redis(ConnectionManager),
}

/// A request's share of one limit: the counter's key, how many it takes, and when the counter's
/// window ends (Unix seconds), taking the counter with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counter {
    pub key: String,
    pub max: u64,
    pub expires_at: i64,
}

/// One thing to count: what it adds, under which key, and when the key expires (Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub key: String,
    pub what: What,
    pub expires_at: i64,
    /// For a counter named from what requests bring: where the day's counter names are listed, so
    /// that a readout, which knows only Redis, finds the counter.
    pub named: Option<Named>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// One more: `INCR`.
    Count,
    /// One more visitor, this hash of one, `PFADD`: a distinct count is a HyperLogLog sketch, a
    /// table that holds no element and yields only how many different ones went in.
    Element([u8; 32]),
}

/// A counter's name in the day's list of names ([`Write::named`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub index: String,
    pub name: String,
}

/// Where a row goes: the day's hash, the id the row is kept under, when the hash expires (Unix
/// seconds) and how many rows it may hold.
#[derive(Debug, Clone, Copy)]
pub struct Slot<'a> {
    pub key: &'a str,
    pub field: &'a str,
    pub expires_at: i64,
    pub max_rows: usize,
}

/// What became of a row written to a day's hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// It is in the hash, merged into the id's row if there was one.
    Stored,
    /// It is not: an id the hash has no row for, and the hash is full, or -- for a visitor -- the
    /// sender has made all the new rows it may.
    Full,
}

/// What a row script is called with: its keys, then its arguments.
struct Call {
    keys: Vec<String>,
    args: Vec<String>,
}

impl Call {
    /// `EVAL script`, for a connection.
    fn eval(&self, script: &str) -> redis::Cmd {
        let mut eval = redis::cmd("EVAL");
        eval.arg(script).arg(self.keys.len());
        for key in &self.keys {
            eval.arg(key);
        }
        for argument in &self.args {
            eval.arg(argument);
        }
        eval
    }
}

/// How [`USAGE_SCRIPT`] is called for `row`, the one place the order of its arguments is written.
fn usage_call(slot: &Slot, row: &InstallDay) -> Call {
    Call {
        keys: vec![slot.key.to_owned()],
        args: vec![
            slot.field.to_owned(),
            serde_json::to_string(row).expect("a row serializes"),
            slot.expires_at.to_string(),
            slot.max_rows.to_string(),
        ],
    }
}

/// How [`VISIT_SCRIPT`] is called for `visit`, under the sender's `budget` of new rows.
fn visit_call(slot: &Slot, visit: &Visit, budget: &Counter) -> Call {
    Call {
        keys: vec![slot.key.to_owned(), budget.key.clone()],
        args: vec![
            slot.field.to_owned(),
            serde_json::to_string(visit).expect("a visit serializes"),
            slot.expires_at.to_string(),
            slot.max_rows.to_string(),
            budget.max.to_string(),
            budget.expires_at.to_string(),
        ],
    }
}

/// How [`UNINSTALL_SCRIPT`] is called for `row`.
fn uninstall_call(slot: &Slot, row: &Uninstalled) -> Call {
    Call {
        keys: vec![slot.key.to_owned()],
        args: vec![
            slot.field.to_owned(),
            serde_json::to_string(row).expect("a row serializes"),
            slot.expires_at.to_string(),
            slot.max_rows.to_string(),
        ],
    }
}

/// What a row script's answer says.
fn put(answer: i64) -> Put {
    if answer == 1 { Put::Stored } else { Put::Full }
}

impl Store {
    pub fn memory() -> Store {
        Store::Memory(Box::default())
    }

    /// Redis at `url`, connected on first use and reconnected after a failure.
    pub fn redis(url: &str) -> redis::RedisResult<Store> {
        let client = redis::Client::open(url)?;
        let config = ConnectionManagerConfig::new()
            .set_connection_timeout(Some(REDIS_TIMEOUT))
            .set_response_timeout(Some(REDIS_TIMEOUT))
            .set_number_of_retries(1)
            .set_max_delay(Duration::from_secs(1));
        Ok(Store::Redis(ConnectionManager::new_lazy_with_config(
            client, config,
        )?))
    }

    /// Adds one to `key`, which expires at `expires_at`.
    pub async fn increment(&self, key: &str, expires_at: i64, now: i64) {
        let write = Write {
            key: key.to_owned(),
            what: What::Count,
            expires_at,
            named: None,
        };
        self.record(&[write], now).await;
    }

    /// Makes each of `writes`, for Redis in one step: a call that fails loses all of them, and the
    /// request that counted goes on.
    pub async fn record(&self, writes: &[Write], now: i64) {
        match self {
            Store::Memory(memory) => memory.lock().record(writes, now),
            Store::Redis(redis) => {
                let mut pipe = redis::pipe();
                for write in writes {
                    match &write.what {
                        What::Count => pipe.cmd("INCR").arg(&write.key).ignore(),
                        What::Element(element) => {
                            pipe.cmd("PFADD").arg(&write.key).arg(&element[..]).ignore()
                        }
                    };
                    pipe.cmd("EXPIREAT")
                        .arg(&write.key)
                        .arg(write.expires_at)
                        .ignore();
                    if let Some(named) = &write.named {
                        pipe.cmd("SADD").arg(&named.index).arg(&named.name).ignore();
                        pipe.cmd("EXPIREAT")
                            .arg(&named.index)
                            .arg(write.expires_at)
                            .ignore();
                    }
                }
                if let Err(error) = within(pipe.query_async::<()>(&mut redis.clone())).await {
                    warn!(%error, writes = writes.len(), "Redis: counts are lost");
                }
            }
        }
    }

    /// The counts under `keys`, 0 for a key never counted; `None` when Redis fails.
    pub async fn values(&self, keys: &[String], now: i64) -> Option<Vec<u64>> {
        match self {
            Store::Memory(memory) => {
                let memory = memory.lock();
                Some(keys.iter().map(|key| memory.value(key, now)).collect())
            }
            Store::Redis(redis) => {
                let mut mget = redis::cmd("MGET");
                mget.arg(keys);
                match within(mget.query_async::<Vec<Option<u64>>>(&mut redis.clone())).await {
                    Ok(values) => Some(values.into_iter().map(Option::unwrap_or_default).collect()),
                    Err(error) => {
                        warn!(%error, "Redis: counts unavailable");
                        None
                    }
                }
            }
        }
    }

    /// How many different elements each of `keys` holds, 0 for a key nothing was added to; `None`
    /// when Redis fails.
    pub async fn distinct_values(&self, keys: &[String], now: i64) -> Option<Vec<u64>> {
        match self {
            Store::Memory(memory) => {
                let memory = memory.lock();
                Some(keys.iter().map(|key| memory.distinct(key, now)).collect())
            }
            Store::Redis(_) if keys.is_empty() => Some(Vec::new()),
            Store::Redis(redis) => {
                let mut pipe = redis::pipe();
                for key in keys {
                    pipe.cmd("PFCOUNT").arg(key);
                }
                match within(pipe.query_async::<Vec<u64>>(&mut redis.clone())).await {
                    Ok(values) => Some(values),
                    Err(error) => {
                        warn!(%error, "Redis: distinct counts unavailable");
                        None
                    }
                }
            }
        }
    }

    /// The counter names each of the day lists `indexes` holds ([`Write::named`]), sorted; `None`
    /// when Redis fails.
    pub async fn names(&self, indexes: &[String], now: i64) -> Option<Vec<Vec<String>>> {
        match self {
            Store::Memory(memory) => {
                let memory = memory.lock();
                Some(
                    indexes
                        .iter()
                        .map(|index| memory.names(index, now))
                        .collect(),
                )
            }
            Store::Redis(_) if indexes.is_empty() => Some(Vec::new()),
            Store::Redis(redis) => {
                let mut pipe = redis::pipe();
                for index in indexes {
                    pipe.cmd("SMEMBERS").arg(index);
                }
                match within(pipe.query_async::<Vec<Vec<String>>>(&mut redis.clone())).await {
                    Ok(mut names) => {
                        names.iter_mut().for_each(|names| names.sort_unstable());
                        Some(names)
                    }
                    Err(error) => {
                        warn!(%error, "Redis: counter names unavailable");
                        None
                    }
                }
            }
        }
    }

    /// The salt kept under `key`: the one already there, else `fresh`, which is kept until
    /// `expires_at`, so that every replica takes the same one. `None` when Redis fails.
    pub async fn salt(
        &self,
        key: &str,
        fresh: [u8; 32],
        expires_at: i64,
        now: i64,
    ) -> Option<[u8; 32]> {
        match self {
            Store::Memory(memory) => Some(memory.lock().salt(key, fresh, expires_at, now)),
            Store::Redis(redis) => {
                let mut pipe = redis::pipe();
                pipe.cmd("SET")
                    .arg(key)
                    .arg(&fresh[..])
                    .arg("NX")
                    .arg("EX")
                    .arg((expires_at - now).max(1))
                    .ignore()
                    .cmd("GET")
                    .arg(key);
                match within(pipe.query_async::<Vec<Option<Vec<u8>>>>(&mut redis.clone())).await {
                    Ok(kept) => kept
                        .into_iter()
                        .next()
                        .flatten()
                        .and_then(|kept| <[u8; 32]>::try_from(kept).ok()),
                    Err(error) => {
                        warn!(%error, key, "Redis: no salt for the distinct counts");
                        None
                    }
                }
            }
        }
    }

    /// Counts a request against each of `counters`, unless one of them is full already: then it
    /// counts nothing and answers the seconds until every full one has expired. A request turned
    /// away by one limit thus uses up none of the others -- a flood from one address can't eat
    /// the day's budget shared by everyone. The check and the count are one step, under the lock
    /// or in one Redis script ([`ADMIT_SCRIPT`]), so requests at once can't all pass on counts
    /// none of them has made yet.
    pub async fn admit(&self, counters: &[Counter], now: i64) -> Result<(), i64> {
        match self {
            Store::Memory(memory) => {
                let mut memory = memory.lock();
                let values: Vec<u64> = counters
                    .iter()
                    .map(|counter| memory.value(&counter.key, now))
                    .collect();
                if let Some(wait) = full(counters, &values, now) {
                    return Err(wait);
                }
                for counter in counters {
                    memory.increment(&counter.key, counter.expires_at, now);
                }
                Ok(())
            }
            Store::Redis(redis) => {
                let mut script = redis::cmd("EVAL");
                script.arg(ADMIT_SCRIPT).arg(counters.len());
                for counter in counters {
                    script.arg(&counter.key);
                }
                for counter in counters {
                    script.arg(counter.max).arg(counter.expires_at);
                }
                match within(script.query_async::<Vec<u64>>(&mut redis.clone())).await {
                    Ok(answer) => admitted(counters, &answer, now),
                    Err(error) => {
                        warn!(%error, "Redis: request let through without its rate limits");
                        Ok(())
                    }
                }
            }
        }
    }

    /// Merges `row`, an install's report of a day, into the row `slot` names ([`InstallDay::merged`]),
    /// in one step: replicas writing the same install at once can't undo each other's numbers.
    /// `None` when Redis fails.
    pub async fn merge_usage(&self, slot: &Slot<'_>, row: &InstallDay, now: i64) -> Option<Put> {
        match self {
            Store::Memory(memory) => Some(memory.lock().merge_usage(slot, row, now)),
            Store::Redis(redis) => {
                evaluated(redis, usage_call(slot, row).eval(USAGE_SCRIPT), "usage row").await
            }
        }
    }

    /// Adds `visit` to the visitor's day the `slot` names ([`SiteDay::merged`]), in one step. A
    /// visitor the day has no row for takes one of the `budget` -- the new rows the sender may
    /// make a day -- and a place in the hash. `None` when Redis fails.
    pub async fn merge_visit(
        &self,
        slot: &Slot<'_>,
        visit: &Visit,
        budget: &Counter,
        now: i64,
    ) -> Option<Put> {
        match self {
            Store::Memory(memory) => Some(memory.lock().merge_visit(slot, visit, budget, now)),
            Store::Redis(redis) => {
                let call = visit_call(slot, visit, budget).eval(VISIT_SCRIPT);
                evaluated(redis, call, "visitor row").await
            }
        }
    }

    /// Keeps `row`, an install's uninstall, under the install's id in the hash `slot` names. `None`
    /// when Redis fails.
    pub async fn put_uninstall(&self, slot: &Slot<'_>, row: &Uninstalled, now: i64) -> Option<Put> {
        match self {
            Store::Memory(memory) => Some(memory.lock().put_uninstall(slot, row, now)),
            Store::Redis(redis) => {
                let call = uninstall_call(slot, row).eval(UNINSTALL_SCRIPT);
                evaluated(redis, call, "uninstall row").await
            }
        }
    }

    /// Every field of the hash `key` with its value, sorted by field; empty for a hash nothing was
    /// written to. `None` when Redis fails.
    pub async fn hash(&self, key: &str, now: i64) -> Option<Vec<(String, String)>> {
        match self {
            Store::Memory(memory) => Some(memory.lock().hash(key, now)),
            Store::Redis(redis) => {
                // Step by step: a day's hash can hold a hundred thousand rows, and one call that
                // reads them all holds up everything else Redis does.
                let mut fields = BTreeMap::new();
                let mut cursor = 0u64;
                loop {
                    let mut scan = redis::cmd("HSCAN");
                    scan.arg(key).arg(cursor).arg("COUNT").arg(SCAN_STEP);
                    match within(scan.query_async::<(u64, Vec<String>)>(&mut redis.clone())).await {
                        Ok((next, flat)) => {
                            let (pairs, _) = flat.as_chunks::<2>();
                            for [field, value] in pairs {
                                fields.insert(field.clone(), value.clone());
                            }
                            cursor = next;
                            if cursor == 0 {
                                return Some(fields.into_iter().collect());
                            }
                        }
                        Err(error) => {
                            warn!(%error, "Redis: rows unavailable");
                            return None;
                        }
                    }
                }
            }
        }
    }

    /// The strings in the set `key`; empty for a set nobody made. `None` when Redis fails.
    pub async fn members(&self, key: &str, now: i64) -> Option<HashSet<String>> {
        match self {
            Store::Memory(memory) => Some(memory.lock().members(key, now)),
            Store::Redis(redis) => {
                let mut members = redis::cmd("SMEMBERS");
                members.arg(key);
                match within(members.query_async::<HashSet<String>>(&mut redis.clone())).await {
                    Ok(members) => Some(members),
                    Err(error) => {
                        warn!(%error, key, "Redis: a set is unavailable");
                        None
                    }
                }
            }
        }
    }

    /// Makes the set `key` hold exactly `members` until `expires_at`, whatever it held; no
    /// `members` is no set. Redis does it in one transaction: a reader never sees half of it.
    /// Whether it was done.
    pub async fn replace_members(
        &self,
        key: &str,
        members: &[String],
        expires_at: i64,
        now: i64,
    ) -> bool {
        match self {
            Store::Memory(memory) => {
                memory.lock().replace_members(key, members, expires_at, now);
                true
            }
            Store::Redis(redis) => {
                let mut pipe = redis::pipe();
                pipe.atomic().cmd("DEL").arg(key).ignore();
                if !members.is_empty() {
                    pipe.cmd("SADD").arg(key).arg(members).ignore();
                    pipe.cmd("EXPIREAT").arg(key).arg(expires_at).ignore();
                }
                match within(pipe.query_async::<()>(&mut redis.clone())).await {
                    Ok(()) => true,
                    Err(error) => {
                        warn!(%error, key, "Redis: a set is not replaced");
                        false
                    }
                }
            }
        }
    }

    /// The string at `key`: `Some(None)` for one never set, or expired. `None` when Redis fails.
    pub async fn text(&self, key: &str, now: i64) -> Option<Option<String>> {
        match self {
            Store::Memory(memory) => Some(memory.lock().text(key, now)),
            Store::Redis(redis) => {
                let mut get = redis::cmd("GET");
                get.arg(key);
                match within(get.query_async::<Option<String>>(&mut redis.clone())).await {
                    Ok(text) => Some(text),
                    Err(error) => {
                        warn!(%error, key, "Redis: a string is unavailable");
                        None
                    }
                }
            }
        }
    }

    /// Makes `key` hold `text` until `expires_at`, whatever it held. Whether it was done.
    pub async fn set_text(&self, key: &str, text: &str, expires_at: i64, now: i64) -> bool {
        match self {
            Store::Memory(memory) => {
                memory.lock().set_text(key, text, expires_at, now);
                true
            }
            Store::Redis(redis) => {
                let mut set = redis::cmd("SET");
                set.arg(key)
                    .arg(text)
                    .arg("EX")
                    .arg((expires_at - now).max(1));
                match within(set.query_async::<()>(&mut redis.clone())).await {
                    Ok(()) => true,
                    Err(error) => {
                        warn!(%error, key, "Redis: a string is not kept");
                        false
                    }
                }
            }
        }
    }

    /// Writes `json` as the row of `slot` whatever it says, in memory: for the tests of what reads
    /// rows, which must not trip over one nobody could have written.
    #[cfg(test)]
    pub fn put_raw(&self, slot: &Slot<'_>, json: &str, now: i64) {
        match self {
            Store::Memory(memory) => memory.lock().keep(slot, json.to_owned(), now),
            Store::Redis(_) => unreachable!("the tests run without Redis"),
        }
    }
}

/// A row script run: what it answered, or `None` when Redis failed.
async fn evaluated(redis: &ConnectionManager, call: redis::Cmd, what: &str) -> Option<Put> {
    match within(call.query_async::<i64>(&mut redis.clone())).await {
        Ok(answer) => Some(put(answer)),
        Err(error) => {
            warn!(%error, "Redis: a {what} is not kept");
            None
        }
    }
}

/// The seconds until every full counter of `counters` expires, if one is full; `values` are
/// their counts. A counter is full at its max.
pub fn full(counters: &[Counter], values: &[u64], now: i64) -> Option<i64> {
    counters
        .iter()
        .zip(values)
        .filter(|(counter, value)| **value >= counter.max)
        .map(|(counter, _)| (counter.expires_at - now).max(1))
        .max()
}

/// What [`ADMIT_SCRIPT`]'s `answer` means for `counters`: taken when it counted, else turned away
/// for as long as [`full`] says of the counts it found.
fn admitted(counters: &[Counter], answer: &[u64], now: i64) -> Result<(), i64> {
    match answer.split_first() {
        Some((0, counts)) => Err(full(counters, counts, now).unwrap_or(1)),
        _ => Ok(()),
    }
}

async fn within<T>(call: impl Future<Output = redis::RedisResult<T>>) -> Result<T, String> {
    match tokio::time::timeout(REDIS_TIMEOUT, call).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err(format!("no answer in {} s", REDIS_TIMEOUT.as_secs())),
    }
}

/// Counters without Redis: this process's alone, gone on restart.
#[derive(Default)]
pub struct Memory {
    /// Each counter's count and when it expires (Unix seconds).
    counters: HashMap<String, (u64, i64)>,
    /// Each distinct counter's elements, exactly: without Redis there is no sketch to keep small.
    sets: HashMap<String, (HashSet<[u8; 32]>, i64)>,
    /// Each day's list of counter names.
    names: HashMap<String, (BTreeSet<String>, i64)>,
    /// The salts of the periods now running.
    salts: HashMap<String, ([u8; 32], i64)>,
    /// The day hashes of rows: each one's fields, the rows as JSON, and when it expires.
    hashes: HashMap<String, (BTreeMap<String, String>, i64)>,
    /// The sets of strings.
    members: HashMap<String, (HashSet<String>, i64)>,
    /// The strings kept whole.
    texts: HashMap<String, (String, i64)>,
    /// When expired counters are next swept out.
    next_sweep: i64,
}

impl Memory {
    fn value(&self, key: &str, now: i64) -> u64 {
        match self.counters.get(key) {
            Some(&(count, expires_at)) if expires_at > now => count,
            _ => 0,
        }
    }

    fn increment(&mut self, key: &str, expires_at: i64, now: i64) {
        self.sweep(now);
        self.bump(key, expires_at, now);
    }

    fn bump(&mut self, key: &str, expires_at: i64, now: i64) {
        let counter = self
            .counters
            .entry(key.to_owned())
            .or_insert((0, expires_at));
        if counter.1 <= now {
            counter.0 = 0;
        }
        *counter = (counter.0 + 1, expires_at);
    }

    /// Drops what has expired, at most once a minute.
    fn sweep(&mut self, now: i64) {
        if now >= self.next_sweep {
            self.counters.retain(|_, (_, expires_at)| *expires_at > now);
            self.sets.retain(|_, (_, expires_at)| *expires_at > now);
            self.names.retain(|_, (_, expires_at)| *expires_at > now);
            self.salts.retain(|_, (_, expires_at)| *expires_at > now);
            self.hashes.retain(|_, (_, expires_at)| *expires_at > now);
            self.members.retain(|_, (_, expires_at)| *expires_at > now);
            self.texts.retain(|_, (_, expires_at)| *expires_at > now);
            self.next_sweep = now + 60;
        }
    }

    fn record(&mut self, writes: &[Write], now: i64) {
        self.sweep(now);
        for write in writes {
            match &write.what {
                What::Count => self.bump(&write.key, write.expires_at, now),
                What::Element(element) => {
                    let set = self
                        .sets
                        .entry(write.key.clone())
                        .or_insert_with(|| (HashSet::new(), write.expires_at));
                    if set.1 <= now {
                        set.0.clear();
                    }
                    set.0.insert(*element);
                    set.1 = write.expires_at;
                }
            }
            if let Some(named) = &write.named {
                let names = self
                    .names
                    .entry(named.index.clone())
                    .or_insert_with(|| (BTreeSet::new(), write.expires_at));
                if names.1 <= now {
                    names.0.clear();
                }
                names.0.insert(named.name.clone());
                names.1 = write.expires_at;
            }
        }
    }

    fn distinct(&self, key: &str, now: i64) -> u64 {
        match self.sets.get(key) {
            Some((set, expires_at)) if *expires_at > now => set.len() as u64,
            _ => 0,
        }
    }

    fn names(&self, index: &str, now: i64) -> Vec<String> {
        match self.names.get(index) {
            Some((names, expires_at)) if *expires_at > now => names.iter().cloned().collect(),
            _ => Vec::new(),
        }
    }

    fn salt(&mut self, key: &str, fresh: [u8; 32], expires_at: i64, now: i64) -> [u8; 32] {
        self.sweep(now);
        match self.salts.get(key) {
            Some((salt, expires_at)) if *expires_at > now => *salt,
            _ => {
                self.salts.insert(key.to_owned(), (fresh, expires_at));
                fresh
            }
        }
    }

    /// The rows of the hash `key`, none if it has expired.
    fn rows(&self, key: &str, now: i64) -> Option<&BTreeMap<String, String>> {
        match self.hashes.get(key) {
            Some((rows, expires_at)) if *expires_at > now => Some(rows),
            _ => None,
        }
    }

    /// Writes `row` as the JSON `json` under the slot's id, the hash expiring as the slot says.
    fn keep(&mut self, slot: &Slot, json: String, now: i64) {
        let (rows, expires_at) = self
            .hashes
            .entry(slot.key.to_owned())
            .or_insert_with(|| (BTreeMap::new(), slot.expires_at));
        if *expires_at <= now {
            rows.clear();
        }
        rows.insert(slot.field.to_owned(), json);
        *expires_at = slot.expires_at;
    }

    /// [`USAGE_SCRIPT`] without Redis.
    fn merge_usage(&mut self, slot: &Slot, row: &InstallDay, now: i64) -> Put {
        self.sweep(now);
        let rows = self.rows(slot.key, now);
        let old = rows.and_then(|rows| rows.get(slot.field));
        let merged = match old {
            Some(old) => match serde_json::from_str::<InstallDay>(old) {
                Ok(kept) => kept.merged(row.clone()),
                Err(_) => row.clone(),
            },
            None if rows.is_some_and(|rows| rows.len() >= slot.max_rows) => return Put::Full,
            None => row.clone(),
        };
        let json = serde_json::to_string(&merged).expect("a row serializes");
        self.keep(slot, json, now);
        Put::Stored
    }

    /// [`VISIT_SCRIPT`] without Redis.
    fn merge_visit(&mut self, slot: &Slot, visit: &Visit, budget: &Counter, now: i64) -> Put {
        self.sweep(now);
        let rows = self.rows(slot.key, now);
        let old = rows.and_then(|rows| rows.get(slot.field));
        let merged = match old {
            Some(old) => match serde_json::from_str::<SiteDay>(old) {
                Ok(kept) => kept.merged(visit),
                Err(_) => SiteDay::first(visit),
            },
            None => {
                if rows.is_some_and(|rows| rows.len() >= slot.max_rows)
                    || self.value(&budget.key, now) >= budget.max
                {
                    return Put::Full;
                }
                self.bump(&budget.key, budget.expires_at, now);
                SiteDay::first(visit)
            }
        };
        let json = serde_json::to_string(&merged).expect("a row serializes");
        self.keep(slot, json, now);
        Put::Stored
    }

    /// [`UNINSTALL_SCRIPT`] without Redis.
    fn put_uninstall(&mut self, slot: &Slot, row: &Uninstalled, now: i64) -> Put {
        self.sweep(now);
        if let Some(rows) = self.rows(slot.key, now)
            && !rows.contains_key(slot.field)
            && rows.len() >= slot.max_rows
        {
            return Put::Full;
        }
        let json = serde_json::to_string(row).expect("a row serializes");
        self.keep(slot, json, now);
        Put::Stored
    }

    fn hash(&self, key: &str, now: i64) -> Vec<(String, String)> {
        self.rows(key, now)
            .map(|rows| {
                rows.iter()
                    .map(|(field, value)| (field.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn members(&self, key: &str, now: i64) -> HashSet<String> {
        match self.members.get(key) {
            Some((members, expires_at)) if *expires_at > now => members.clone(),
            _ => HashSet::new(),
        }
    }

    fn text(&self, key: &str, now: i64) -> Option<String> {
        match self.texts.get(key) {
            Some((text, expires_at)) if *expires_at > now => Some(text.clone()),
            _ => None,
        }
    }

    fn set_text(&mut self, key: &str, text: &str, expires_at: i64, now: i64) {
        self.sweep(now);
        self.texts
            .insert(key.to_owned(), (text.to_owned(), expires_at));
    }

    fn replace_members(&mut self, key: &str, members: &[String], expires_at: i64, now: i64) {
        self.sweep(now);
        if members.is_empty() {
            self.members.remove(key);
        } else {
            self.members.insert(
                key.to_owned(),
                (members.iter().cloned().collect(), expires_at),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use mlua::{FromLuaMulti, Lua, Value, Variadic};
    use oracle_protocol::{Day, ReportSource};

    use super::*;
    use crate::limits;
    use crate::rows::{Kind, expires_at};

    /// What a key of [`LuaRedis`] holds.
    enum Stored {
        Count(u64),
        Hash(BTreeMap<String, String>),
    }

    struct Key {
        stored: Stored,
        /// When `EXPIREAT` has said it expires (Unix seconds).
        expiry: Option<i64>,
    }

    /// Redis as the scripts see it: Lua 5.1, which Redis embeds, with `redis.call` over keys that
    /// expire on this stand-in's clock, and `cjson`, which Redis loads into every script.
    struct LuaRedis {
        lua: Lua,
        now: Rc<Cell<i64>>,
        keys: Rc<RefCell<HashMap<String, Key>>>,
    }

    /// An argument of `redis.call` as Redis takes it: text, whether Lua gave a string or a number.
    fn word(value: &Value) -> mlua::Result<String> {
        match value {
            Value::String(text) => Ok(text.to_string_lossy()),
            Value::Integer(number) => Ok(number.to_string()),
            Value::Number(number) => Ok(number.to_string()),
            other => Err(mlua::Error::runtime(format!(
                "a {} is no argument of redis.call",
                other.type_name()
            ))),
        }
    }

    /// A JSON value as `cjson.decode` makes it in Lua.
    fn json_to_lua(lua: &Lua, json: &serde_json::Value) -> mlua::Result<Value> {
        Ok(match json {
            serde_json::Value::Null => Value::NULL,
            serde_json::Value::Bool(flag) => Value::Boolean(*flag),
            serde_json::Value::Number(number) => match number.as_i64() {
                Some(number) => Value::Integer(number),
                None => Value::Number(number.as_f64().unwrap_or_default()),
            },
            serde_json::Value::String(text) => Value::String(lua.create_string(text)?),
            serde_json::Value::Array(items) => {
                let table = lua.create_table()?;
                for (at, item) in items.iter().enumerate() {
                    table.raw_set(at as i64 + 1, json_to_lua(lua, item)?)?;
                }
                Value::Table(table)
            }
            serde_json::Value::Object(fields) => {
                let table = lua.create_table()?;
                for (name, field) in fields {
                    table.raw_set(name.as_str(), json_to_lua(lua, field)?)?;
                }
                Value::Table(table)
            }
        })
    }

    /// A Lua value as `cjson.encode` writes it: a table that is a sequence is an array, any other
    /// -- an empty one too -- an object.
    fn lua_to_json(value: &Value) -> mlua::Result<serde_json::Value> {
        Ok(match value {
            Value::Nil => serde_json::Value::Null,
            Value::Boolean(flag) => (*flag).into(),
            Value::Integer(number) => (*number).into(),
            Value::Number(number) if number.fract() == 0.0 && number.abs() < 1e15 => {
                (*number as i64).into()
            }
            Value::Number(number) => serde_json::Number::from_f64(*number)
                .map_or(serde_json::Value::Null, serde_json::Value::Number),
            Value::String(text) => text.to_string_lossy().into(),
            Value::Table(table) => {
                let pairs: Vec<(Value, Value)> = table.pairs().collect::<mlua::Result<_>>()?;
                let length = table.raw_len();
                if !pairs.is_empty() && pairs.len() == length {
                    let mut items = Vec::with_capacity(length);
                    for at in 1..=length {
                        items.push(lua_to_json(&table.raw_get::<Value>(at as i64)?)?);
                    }
                    serde_json::Value::Array(items)
                } else {
                    let mut fields = serde_json::Map::new();
                    for (name, field) in &pairs {
                        let Value::String(name) = name else {
                            return Err(mlua::Error::runtime("a table with a key that is no name"));
                        };
                        fields.insert(name.to_string_lossy(), lua_to_json(field)?);
                    }
                    serde_json::Value::Object(fields)
                }
            }
            other => {
                return Err(mlua::Error::runtime(format!(
                    "a {} can't be JSON",
                    other.type_name()
                )));
            }
        })
    }

    impl LuaRedis {
        fn new() -> LuaRedis {
            let lua = Lua::new();
            let now = Rc::new(Cell::new(0));
            let keys = Rc::new(RefCell::new(HashMap::<String, Key>::new()));
            let (clock, db) = (now.clone(), keys.clone());
            let call = lua
                .create_function(move |lua, arguments: Variadic<Value>| {
                    let words: Vec<String> =
                        arguments.iter().map(word).collect::<mlua::Result<_>>()?;
                    let [command, key, rest @ ..] = words.as_slice() else {
                        return Err(mlua::Error::runtime("redis.call wants a command and a key"));
                    };
                    let mut keys = db.borrow_mut();
                    if keys
                        .get(key)
                        .is_some_and(|held| held.expiry.is_some_and(|at| at <= clock.get()))
                    {
                        keys.remove(key);
                    }
                    let text = |text: &str| -> mlua::Result<Value> {
                        Ok(Value::String(lua.create_string(text)?))
                    };
                    // Redis's nil, as its Lua sees it.
                    let nil = || -> mlua::Result<Value> { Ok(Value::Boolean(false)) };
                    match (command.as_str(), rest) {
                        ("GET", []) => match keys.get(key) {
                            Some(Key {
                                stored: Stored::Count(count),
                                ..
                            }) => text(&count.to_string()),
                            _ => nil(),
                        },
                        ("INCR", []) => {
                            let held = keys.entry(key.clone()).or_insert(Key {
                                stored: Stored::Count(0),
                                expiry: None,
                            });
                            let Stored::Count(count) = &mut held.stored else {
                                return Err(mlua::Error::runtime("WRONGTYPE"));
                            };
                            *count += 1;
                            Ok(Value::Integer(*count as i64))
                        }
                        ("EXPIREAT", [at]) => {
                            let Ok(at) = at.parse::<i64>() else {
                                return Err(mlua::Error::runtime("EXPIREAT without a time"));
                            };
                            if let Some(held) = keys.get_mut(key) {
                                held.expiry = Some(at);
                            }
                            Ok(Value::Integer(1))
                        }
                        ("HGET", [field]) => match keys.get(key) {
                            Some(Key {
                                stored: Stored::Hash(hash),
                                ..
                            }) => hash.get(field).map_or_else(nil, |value| text(value)),
                            _ => nil(),
                        },
                        ("HEXISTS", [field]) => match keys.get(key) {
                            Some(Key {
                                stored: Stored::Hash(hash),
                                ..
                            }) => Ok(Value::Integer(i64::from(hash.contains_key(field)))),
                            _ => Ok(Value::Integer(0)),
                        },
                        ("HLEN", []) => match keys.get(key) {
                            Some(Key {
                                stored: Stored::Hash(hash),
                                ..
                            }) => Ok(Value::Integer(hash.len() as i64)),
                            _ => Ok(Value::Integer(0)),
                        },
                        ("HSET", [field, value]) => {
                            let held = keys.entry(key.clone()).or_insert(Key {
                                stored: Stored::Hash(BTreeMap::new()),
                                expiry: None,
                            });
                            let Stored::Hash(hash) = &mut held.stored else {
                                return Err(mlua::Error::runtime("WRONGTYPE"));
                            };
                            let added = hash.insert(field.clone(), value.clone()).is_none();
                            Ok(Value::Integer(i64::from(added)))
                        }
                        (other, _) => Err(mlua::Error::runtime(format!("unexpected {other}"))),
                    }
                })
                .unwrap();
            let redis = lua.create_table().unwrap();
            redis.set("call", call).unwrap();
            lua.globals().set("redis", redis).unwrap();

            let cjson = lua.create_table().unwrap();
            let decode = lua
                .create_function(|lua, text: String| {
                    let json: serde_json::Value =
                        serde_json::from_str(&text).map_err(mlua::Error::external)?;
                    json_to_lua(lua, &json)
                })
                .unwrap();
            let encode = lua
                .create_function(|_, value: Value| lua_to_json(&value).map(|json| json.to_string()))
                .unwrap();
            cjson.set("decode", decode).unwrap();
            cjson.set("encode", encode).unwrap();
            lua.globals().set("cjson", cjson).unwrap();
            LuaRedis { lua, now, keys }
        }

        /// `script` run with `keys` and `arguments` at `now`, as `EVAL` runs it.
        fn run<T: FromLuaMulti>(
            &self,
            script: &str,
            keys: &[String],
            arguments: &[String],
            now: i64,
        ) -> T {
            self.now.set(now);
            let globals = self.lua.globals();
            globals.set("KEYS", keys.to_vec()).unwrap();
            // Redis hands every argument over as a string.
            globals.set("ARGV", arguments.to_vec()).unwrap();
            self.lua.load(script).eval().unwrap()
        }

        /// [`Store::admit`] the way its Redis path runs, the script run here.
        fn admit(&self, counters: &[Counter], now: i64) -> Result<(), i64> {
            let keys: Vec<String> = counters.iter().map(|counter| counter.key.clone()).collect();
            let arguments: Vec<String> = counters
                .iter()
                .flat_map(|counter| [counter.max.to_string(), counter.expires_at.to_string()])
                .collect();
            let answer: Vec<u64> = self.run(ADMIT_SCRIPT, &keys, &arguments, now);
            admitted(counters, &answer, now)
        }

        fn merge_usage(&self, slot: &Slot, row: &InstallDay, now: i64) -> Put {
            let call = usage_call(slot, row);
            put(self.run(USAGE_SCRIPT, &call.keys, &call.args, now))
        }

        fn merge_visit(&self, slot: &Slot, visit: &Visit, budget: &Counter, now: i64) -> Put {
            let call = visit_call(slot, visit, budget);
            put(self.run(VISIT_SCRIPT, &call.keys, &call.args, now))
        }

        fn put_uninstall(&self, slot: &Slot, row: &Uninstalled, now: i64) -> Put {
            let call = uninstall_call(slot, row);
            put(self.run(UNINSTALL_SCRIPT, &call.keys, &call.args, now))
        }

        /// The fields of the hash `key`, as [`Store::hash`] lists them; the JSON of each is read
        /// into a `T`, so that two JSON texts that say the same thing are equal.
        fn hash<T: serde::de::DeserializeOwned>(&self, key: &str, now: i64) -> Vec<(String, T)> {
            let keys = self.keys.borrow();
            match keys.get(key) {
                Some(Key {
                    stored: Stored::Hash(hash),
                    expiry,
                }) if expiry.is_none_or(|at| at > now) => hash
                    .iter()
                    .map(|(field, json)| (field.clone(), serde_json::from_str(json).unwrap()))
                    .collect(),
                _ => Vec::new(),
            }
        }

        /// When the hash `key` expires, as `EXPIREAT` left it.
        fn expiry(&self, key: &str) -> Option<i64> {
            self.keys.borrow().get(key).and_then(|held| held.expiry)
        }
    }

    #[tokio::test]
    async fn the_redis_script_admits_exactly_as_the_memory_store_does() {
        let memory = Store::memory();
        let redis = LuaRedis::new();
        // 2026-09-26 12:00 in Moscow, then a day and a half of reports from 40 clients through
        // both sources: every limit fills, refuses and opens again with its window.
        let mut now = 1_790_413_200;
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let (mut taken, mut refused) = (0, 0);
        for _ in 0..3000 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let roll = seed >> 33;
            now += (roll % 90) as i64;
            let source = if roll & 1 == 0 {
                ReportSource::App
            } else {
                ReportSource::Site
            };
            let client = format!("client-{}", (roll >> 8) % 40);
            let counters = limits::counters(source, &client, now);
            let expected = memory.admit(&counters, now).await;
            assert_eq!(
                redis.admit(&counters, now),
                expected,
                "{source:?} from {client} at {now}"
            );
            if expected.is_ok() {
                taken += 1;
            } else {
                refused += 1;
            }
        }
        assert!(
            taken > 300 && refused > 300,
            "{taken} taken, {refused} refused"
        );
    }

    /// 2026-09-26 12:00 in Moscow.
    const NOON: i64 = 1_790_413_200;

    /// A small deterministic random source, as the test above has it.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, below: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % below
        }
    }

    fn slot_of<'a>(key: &'a str, field: &'a str, max_rows: usize) -> Slot<'a> {
        Slot {
            key,
            field,
            expires_at: expires_at(Day::of(NOON)),
            max_rows,
        }
    }

    #[tokio::test]
    async fn the_usage_script_merges_exactly_as_the_memory_store_does() {
        let memory = Store::memory();
        let redis = LuaRedis::new();
        let key = Kind::Usage.key(Day::of(NOON));
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        let names = [
            "start",
            "price_check",
            "link_wiki",
            "trade_button",
            "tour_finished",
        ];
        let (mut stored, mut full) = (0, 0);
        // Six installs share a hash with room for five: the sixth to turn up is turned away, and
        // each of the others reports its day again and again, in no order, with any numbers.
        for step in 0..600 {
            let install = format!("install-{}", dice.roll(6));
            let mut counts = BTreeMap::new();
            for name in names {
                if dice.roll(2) == 0 {
                    counts.insert(name.to_owned(), dice.roll(500) as u32);
                }
            }
            let row = InstallDay {
                installed: Day::of(NOON).minus(dice.roll(30) as i64),
                version: ["0.2.8", "0.2.9", "other"][dice.roll(3) as usize].to_owned(),
                lang: ["en", "ru"][dice.roll(2) as usize].to_owned(),
                game_minutes: dice.roll(1441) as u32,
                counts,
            };
            let slot = slot_of(&key, &install, 5);
            let now = NOON + step;
            let expected = memory.merge_usage(&slot, &row, now).await;
            assert_eq!(
                Some(redis.merge_usage(&slot, &row, now)),
                expected,
                "step {step}"
            );
            match expected {
                Some(Put::Stored) => stored += 1,
                _ => full += 1,
            }
            let kept = memory.hash(&key, now).await.unwrap();
            let kept: Vec<(String, InstallDay)> = kept
                .into_iter()
                .map(|(field, json)| (field, serde_json::from_str(&json).unwrap()))
                .collect();
            assert_eq!(redis.hash::<InstallDay>(&key, now), kept, "step {step}");
        }
        assert!(stored > 400 && full > 10, "{stored} stored, {full} full");
        // One hash, expiring 120 days after its day ends, as the memory's does.
        assert_eq!(redis.expiry(&key), Some(expires_at(Day::of(NOON))));
    }

    #[tokio::test]
    async fn the_visit_script_merges_exactly_as_the_memory_store_does() {
        let memory = Store::memory();
        let redis = LuaRedis::new();
        let day = Day::of(NOON);
        let key = Kind::Site.key(day);
        let mut dice = Dice(0x2545_f491_4f6c_dd1d);
        let (mut stored, mut full) = (0, 0);
        for step in 0..900 {
            // Twelve visitors from three addresses, which may make three new rows a day each --
            // one of each one's four visitors is turned away -- into a hash with room for seven.
            let visitor = dice.roll(12);
            let sender = visitor % 3;
            let budget = Counter {
                key: format!("oracle:rl:visitors-day:sender-{sender}:{day}"),
                max: 3,
                expires_at: day.end(),
            };
            let download = dice.roll(4) == 0;
            let visit = Visit {
                pages: u32::from(!download),
                source: ["reddit", "direct", "search"][dice.roll(3) as usize],
                lang: (!download).then(|| ["en", "ru"][dice.roll(2) as usize]),
                downloaded: download,
                new: dice.roll(2) == 0,
            };
            let field = format!("visitor-{visitor}");
            let slot = slot_of(&key, &field, 7);
            let now = NOON + step;
            let expected = memory.merge_visit(&slot, &visit, &budget, now).await;
            assert_eq!(
                Some(redis.merge_visit(&slot, &visit, &budget, now)),
                expected,
                "step {step}"
            );
            match expected {
                Some(Put::Stored) => stored += 1,
                _ => full += 1,
            }
            let kept = memory.hash(&key, now).await.unwrap();
            let kept: Vec<(String, SiteDay)> = kept
                .into_iter()
                .map(|(field, json)| (field, serde_json::from_str(&json).unwrap()))
                .collect();
            assert_eq!(redis.hash::<SiteDay>(&key, now), kept, "step {step}");
            let counters: Vec<String> = (0..3)
                .map(|sender| format!("oracle:rl:visitors-day:sender-{sender}:{day}"))
                .collect();
            let made = memory.values(&counters, now).await.unwrap();
            let made_in_redis: Vec<u64> = counters
                .iter()
                .map(|counter| match redis.keys.borrow().get(counter) {
                    Some(Key {
                        stored: Stored::Count(count),
                        ..
                    }) => *count,
                    _ => 0,
                })
                .collect();
            assert_eq!(made_in_redis, made, "step {step}");
        }
        assert!(stored > 300 && full > 100, "{stored} stored, {full} full");
    }

    #[tokio::test]
    async fn the_uninstall_script_keeps_rows_exactly_as_the_memory_store_does() {
        let memory = Store::memory();
        let redis = LuaRedis::new();
        let key = Kind::Uninstall.key(Day::of(NOON));
        let mut dice = Dice(0xdead_beef_cafe_f00d);
        let mut full = 0;
        for step in 0..300 {
            let install = format!("install-{}", dice.roll(8));
            let row = Uninstalled {
                installed: Day::of(NOON).minus(dice.roll(30) as i64),
                version: ["0.2.8", "other"][dice.roll(2) as usize].to_owned(),
            };
            let slot = slot_of(&key, &install, 6);
            let now = NOON + step;
            let expected = memory.put_uninstall(&slot, &row, now).await;
            assert_eq!(
                Some(redis.put_uninstall(&slot, &row, now)),
                expected,
                "step {step}"
            );
            full += i32::from(expected == Some(Put::Full));
            let kept = memory.hash(&key, now).await.unwrap();
            let kept: Vec<(String, Uninstalled)> = kept
                .into_iter()
                .map(|(field, json)| (field, serde_json::from_str(&json).unwrap()))
                .collect();
            assert_eq!(redis.hash::<Uninstalled>(&key, now), kept, "step {step}");
        }
        assert!(full > 20, "{full} turned away");
    }

    #[tokio::test]
    async fn a_row_that_cannot_be_read_is_written_over_even_in_a_full_hash() {
        let key = Kind::Usage.key(Day::of(NOON));
        let row = InstallDay {
            installed: Day::of(NOON),
            version: "0.2.8".to_owned(),
            lang: "ru".to_owned(),
            game_minutes: 5,
            counts: BTreeMap::new(),
        };
        // A hash with one row, which is no JSON, in a hash that holds one at most.
        let memory = Store::memory();
        let redis = LuaRedis::new();
        let Store::Memory(inner) = &memory else {
            unreachable!()
        };
        inner
            .lock()
            .keep(&slot_of(&key, "broken", 1), "{not json".to_owned(), NOON);
        redis.keys.borrow_mut().insert(
            key.clone(),
            Key {
                stored: Stored::Hash(BTreeMap::from([(
                    "broken".to_owned(),
                    "{not json".to_owned(),
                )])),
                expiry: None,
            },
        );
        let slot = slot_of(&key, "broken", 1);
        assert_eq!(
            memory.merge_usage(&slot, &row, NOON).await,
            Some(Put::Stored)
        );
        assert_eq!(redis.merge_usage(&slot, &row, NOON), Put::Stored);
        assert_eq!(
            redis.hash::<InstallDay>(&key, NOON),
            vec![("broken".to_owned(), row.clone())]
        );
        // Another install finds the hash full, in both.
        let other = slot_of(&key, "another", 1);
        assert_eq!(
            memory.merge_usage(&other, &row, NOON).await,
            Some(Put::Full)
        );
        assert_eq!(redis.merge_usage(&other, &row, NOON), Put::Full);
    }

    #[tokio::test]
    async fn a_days_hash_is_gone_after_its_expiry_and_starts_over() {
        let store = Store::memory();
        let day = Day::of(NOON);
        let key = Kind::Uninstall.key(day);
        let row = Uninstalled {
            installed: day,
            version: "0.2.8".to_owned(),
        };
        let slot = slot_of(&key, "install-1", 10);
        assert_eq!(
            store.put_uninstall(&slot, &row, NOON).await,
            Some(Put::Stored)
        );
        assert_eq!(store.hash(&key, NOON).await.unwrap().len(), 1);
        let gone = expires_at(day);
        assert_eq!(store.hash(&key, gone - 1).await.unwrap().len(), 1);
        assert_eq!(store.hash(&key, gone).await.unwrap(), Vec::new());
        // Written after it expired, the hash starts over: the new row is the only one in it.
        let late = Slot {
            field: "install-2",
            expires_at: gone + 1000,
            ..slot
        };
        assert_eq!(
            store.put_uninstall(&late, &row, gone).await,
            Some(Put::Stored)
        );
        let fields: Vec<String> = store
            .hash(&key, gone + 1)
            .await
            .unwrap()
            .into_iter()
            .map(|(field, _)| field)
            .collect();
        assert_eq!(fields, ["install-2"]);
    }

    #[tokio::test]
    async fn a_set_is_replaced_whole_and_expires() {
        let store = Store::memory();
        let strings = |items: &[&str]| -> Vec<String> {
            items.iter().map(|item| (*item).to_owned()).collect()
        };
        assert!(store.members("set", NOON).await.unwrap().is_empty());
        assert!(
            store
                .replace_members("set", &strings(&["a", "b"]), NOON + 100, NOON)
                .await
        );
        assert_eq!(
            store.members("set", NOON).await.unwrap(),
            HashSet::from(["a".to_owned(), "b".to_owned()])
        );
        // The second call replaces the first's members, it doesn't add to them.
        assert!(
            store
                .replace_members("set", &strings(&["c"]), NOON + 200, NOON + 1)
                .await
        );
        assert_eq!(
            store.members("set", NOON + 1).await.unwrap(),
            HashSet::from(["c".to_owned()])
        );
        assert!(store.members("set", NOON + 199).await.unwrap().len() == 1);
        assert!(store.members("set", NOON + 200).await.unwrap().is_empty());
        // No members is no set.
        assert!(
            store
                .replace_members("set", &strings(&["d"]), NOON + 300, NOON + 2)
                .await
        );
        assert!(
            store
                .replace_members("set", &[], NOON + 300, NOON + 3)
                .await
        );
        assert!(store.members("set", NOON + 3).await.unwrap().is_empty());
    }
}
