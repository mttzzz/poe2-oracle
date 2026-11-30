//! Where a visitor came from, as the site's visitor rows say: the group of sites the `Referer`
//! header names, from a closed list, so that a stranger's header can't make up what a row holds.
//!
//! Browsers send the address of the page a link was on, and across sites only its origin
//! (`https://www.google.com/`) unless that page says otherwise. Only the host is read, and it
//! only picks a group; the rest of the header goes nowhere. The service's own site is no way in:
//! a reader moving between its pages names it, and that is no source.

/// The groups of referring sites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// A web search: Google, Bing, Yandex, DuckDuckGo, Ecosia, Yahoo.
    Search,
    Reddit,
    GitHub,
    YouTube,
    Discord,
    /// The pathofexile.com forum and the rest of that site.
    PoeForum,
    /// Steam's community and store.
    Steam,
    Twitch,
    /// Twitter, which is X now, and its short links.
    X,
    Telegram,
    Vk,
    /// Any other site.
    Other,
}

impl Group {
    /// Its name in a row's `source`.
    pub fn name(self) -> &'static str {
        match self {
            Group::Search => "search",
            Group::Reddit => "reddit",
            Group::GitHub => "github",
            Group::YouTube => "youtube",
            Group::Discord => "discord",
            Group::PoeForum => "poe_forum",
            Group::Steam => "steam",
            Group::Twitch => "twitch",
            Group::X => "x",
            Group::Telegram => "telegram",
            Group::Vk => "vk",
            Group::Other => "other",
        }
    }

    /// The group of the site `referer` -- a `Referer` header's value -- names; `None` when it
    /// names no site at all, or one of `own`, the hosts the service itself answers as (lowercase,
    /// without a port): the reader came from the service's own page.
    pub fn of(referer: &str, own: &[&str]) -> Option<Group> {
        let host = host_of(referer)?.to_ascii_lowercase();
        if own.iter().any(|own| in_domain(&host, own)) {
            return None;
        }
        if is_search(&host) {
            return Some(Group::Search);
        }
        let sites: [(Group, &[&str]); 10] = [
            (Group::Reddit, &["reddit.com", "redd.it"]),
            (Group::GitHub, &["github.com"]),
            (Group::YouTube, &["youtube.com", "youtu.be"]),
            (
                Group::Discord,
                &["discord.com", "discordapp.com", "discord.gg"],
            ),
            (Group::PoeForum, &["pathofexile.com"]),
            (Group::Steam, &["steamcommunity.com", "steampowered.com"]),
            (Group::Twitch, &["twitch.tv"]),
            (Group::X, &["twitter.com", "x.com", "t.co"]),
            (Group::Telegram, &["t.me", "telegram.me", "telegram.org"]),
            (Group::Vk, &["vk.com", "vk.ru", "vkontakte.ru"]),
        ];
        let group = sites
            .into_iter()
            .find(|(_, domains)| domains.iter().any(|domain| in_domain(&host, domain)))
            .map_or(Group::Other, |(group, _)| group);
        Some(group)
    }
}

/// The search engines, as the label that names them in a host: `www.google.com`, `google.co.uk`,
/// `yandex.ru`, `search.yahoo.com`.
const SEARCH_ENGINES: [&str; 6] = ["google", "bing", "yandex", "duckduckgo", "ecosia", "yahoo"];

/// Whether `host` is a search engine's: one of its labels, which isn't the last (the top-level
/// domain), is an engine's name.
fn is_search(host: &str) -> bool {
    let mut labels = host.split('.');
    labels.next_back();
    labels.any(|label| SEARCH_ENGINES.contains(&label))
}

/// Whether `host` is `domain` or a subdomain of it.
fn in_domain(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|before| before.ends_with('.'))
}

/// The host of the URL `url`, as written: the part between `scheme://` and the first `/`, `?` or
/// `#`, without credentials, port and trailing dot. `None` for a text that is no URL, an address
/// in brackets (an IPv6 literal is no site) or an empty host.
pub fn host_of(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    // The first `://` of a longer text can sit in its query: `x?u=http://google.com`.
    if scheme.is_empty()
        || !scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    {
        return None;
    }
    authority_host(rest.split(['/', '?', '#']).next()?)
}

/// The host of `authority` -- `user@host:port` -- without credentials, port and trailing dot.
pub fn authority_host(authority: &str) -> Option<&str> {
    let authority = authority.rsplit('@').next()?;
    if authority.starts_with('[') {
        return None;
    }
    let host = authority.split(':').next()?.trim_end_matches('.');
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the service answers in these tests.
    const OWN: &[&str] = &["oracle.pushka.biz"];

    fn group(referer: &str) -> Option<&'static str> {
        Group::of(referer, OWN).map(Group::name)
    }

    #[test]
    fn a_referrer_belongs_to_one_group_of_the_closed_list() {
        for (referer, expected) in [
            // Search engines, under any of their domains.
            ("https://www.google.com/", "search"),
            ("https://www.google.co.uk/", "search"),
            ("https://google.ru/search?q=poe2+price+check", "search"),
            ("https://www.bing.com/", "search"),
            ("https://yandex.ru/", "search"),
            ("https://yandex.com.tr/", "search"),
            ("https://duckduckgo.com/", "search"),
            ("https://www.ecosia.org/", "search"),
            ("https://search.yahoo.com/", "search"),
            ("https://search.yahoo.co.jp/", "search"),
            // The rest, and their subdomains.
            ("https://www.reddit.com/", "reddit"),
            (
                "https://old.reddit.com/r/pathofexile2/comments/abc/",
                "reddit",
            ),
            ("https://redd.it/abc", "reddit"),
            ("https://github.com/mttzzz/poe2-oracle", "github"),
            ("https://www.youtube.com/", "youtube"),
            ("https://m.youtube.com/watch?v=abc", "youtube"),
            ("https://youtu.be/abc", "youtube"),
            ("https://discord.com/", "discord"),
            ("https://discordapp.com/channels/1/2", "discord"),
            ("https://discord.gg/invite", "discord"),
            (
                "https://www.pathofexile.com/forum/view-thread/1",
                "poe_forum",
            ),
            (
                "https://steamcommunity.com/sharedfiles/filedetails/?id=3830961252",
                "steam",
            ),
            ("https://store.steampowered.com/", "steam"),
            ("https://www.twitch.tv/", "twitch"),
            ("https://twitter.com/", "x"),
            ("https://mobile.twitter.com/", "x"),
            ("https://x.com/", "x"),
            ("https://t.co/abc123", "x"),
            ("https://t.me/channel", "telegram"),
            ("https://web.telegram.org/", "telegram"),
            ("https://vk.com/away.php?to=x", "vk"),
            ("https://m.vk.com/", "vk"),
            // Any other site.
            ("https://poe2db.tw/us/", "other"),
            ("https://www.poe2wiki.net/", "other"),
            ("https://ya.ru/", "other"),
            ("http://203.0.113.5/page", "other"),
            // A host only looks like one of them.
            ("https://notreddit.com/", "other"),
            ("https://reddit.com.evil.example/", "other"),
            ("https://xx.com/", "other"),
            ("https://nottwitter.com/", "other"),
            ("https://googlevideo.example/", "other"),
        ] {
            assert_eq!(group(referer), Some(expected), "{referer}");
        }
    }

    #[test]
    fn a_referrer_that_names_no_site_or_the_services_own_is_no_source() {
        for referer in [
            "",
            "-",
            "null",
            "/ru/",
            "oracle.pushka.biz",
            // The service's own pages, and its subdomains.
            "https://oracle.pushka.biz/",
            "https://oracle.pushka.biz/guide/ru/index.html",
            "https://ORACLE.pushka.biz:8443/ru/?from=reddit",
            "https://www.oracle.pushka.biz/",
            // Not a URL, an address in brackets, no host.
            "x?u=http://www.google.com/",
            "https:///path",
            "https://[2001:db8::1]/",
            "://google.com/",
        ] {
            assert_eq!(group(referer), None, "{referer:?}");
        }
        // The host is the service's, whatever the case.
        assert_eq!(Group::of("https://Oracle.Pushka.Biz/", OWN), None);
        // With no own host given, it is a site like any other.
        assert_eq!(
            Group::of("https://oracle.pushka.biz/", &[]),
            Some(Group::Other)
        );
    }

    #[test]
    fn every_group_has_its_name() {
        for (group, name) in [
            (Group::Search, "search"),
            (Group::Reddit, "reddit"),
            (Group::GitHub, "github"),
            (Group::YouTube, "youtube"),
            (Group::Discord, "discord"),
            (Group::PoeForum, "poe_forum"),
            (Group::Steam, "steam"),
            (Group::Twitch, "twitch"),
            (Group::X, "x"),
            (Group::Telegram, "telegram"),
            (Group::Vk, "vk"),
            (Group::Other, "other"),
        ] {
            assert_eq!(group.name(), name);
        }
    }

    #[test]
    fn the_host_is_what_stands_between_the_scheme_and_the_path() {
        for (url, host) in [
            ("https://www.google.com/search?q=a", Some("www.google.com")),
            ("http://example.org:8080/a", Some("example.org")),
            ("https://user:secret@example.org/a", Some("example.org")),
            ("https://example.org./a", Some("example.org")),
            (
                "android-app://com.google.android.googlequicksearchbox/",
                Some("com.google.android.googlequicksearchbox"),
            ),
            ("https://example.org?x=1", Some("example.org")),
            ("https://example.org#top", Some("example.org")),
            ("example.org/a", None),
            ("https://", None),
        ] {
            assert_eq!(host_of(url), host, "{url}");
        }
    }
}
