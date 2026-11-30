//! Which User-Agents are no person at a browser: crawlers, link previewers, HTTP libraries and
//! command-line tools, headless browsers, monitors and scanners, and requests with no User-Agent.
//!
//! Such a request is counted as a bot's and nothing else: not as a page view, a visitor, a row or
//! a download of the site's ([`crate::stats::Stat::BotPageView`], [`crate::stats::Stat::BotDownload`]),
//! so that the numbers say how many people came and not how often the web looked at the site. A
//! User-Agent is whatever the sender writes, so this tells honest bots and tools from browsers and
//! nothing more: a script that dresses as Firefox is a visitor. The app's own User-Agent is
//! the app's, never a bot's ([`crate::distinct::Who::bot`]).
//!
//! The rule has two halves. A name on the list below, anywhere in the text, makes a bot: the
//! crawlers and previewers that put a browser's words in front of their own name, and the tools
//! that do so too. And every browser's User-Agent starts with `Mozilla/` (Chrome, Edge, Firefox,
//! Safari, Opera since 15, Yandex, Samsung, Brave, the in-app browsers) or, in old Opera and Opera
//! Mini, `Opera/`: a User-Agent that starts with neither is a program that fetches pages, whatever
//! its name -- `curl/8.5.0`, `Go-http-client/1.1`, `okhttp/4.12.0` -- so the long tail of tools is
//! caught without being listed.

/// Names, in lowercase, that make a User-Agent a bot's wherever they stand in it.
const NAMES: &[&str] = &[
    // Crawlers, previewers and fetchers that name themselves, which nearly all do with "bot":
    // Googlebot, bingbot, YandexBot, DuckDuckBot, Applebot, AhrefsBot, SemrushBot, PetalBot, GPTBot,
    // ClaudeBot, Discordbot, TelegramBot, Twitterbot, Slackbot, LinkedInBot, redditbot, Facebot,
    // and the robots.txt links of Slack-ImgProxy and Mail.RU_Bot.
    "bot",
    "crawl",
    "spider",
    "slurp",
    "scrape",
    "fetcher",
    "preview",
    "mediapartners",
    "yeti/",
    // Link previewers with names of their own.
    "facebookexternalhit",
    "whatsapp",
    "vkshare",
    "embedly",
    "iframely",
    "pinterest",
    "flipboard",
    "quora link",
    "outbrain",
    // HTTP libraries and command-line tools.
    "curl",
    "wget",
    "python",
    "go-http-client",
    "okhttp",
    "java/",
    "apache-httpclient",
    "libwww",
    "httpie",
    "axios",
    "node-fetch",
    "undici",
    "postman",
    "insomnia",
    "reqwest",
    "guzzle",
    "scrapy",
    "aiohttp",
    "httpx",
    // Headless browsers and test drivers.
    "headless",
    "phantomjs",
    "puppeteer",
    "playwright",
    "selenium",
    "webdriver",
    "cypress",
    "jsdom",
    // Monitors and page-speed tests.
    "uptime",
    "pingdom",
    "statuscake",
    "site24x7",
    "zabbix",
    "nagios",
    "datadog",
    "newrelic",
    "kube-probe",
    "healthcheck",
    "lighthouse",
    "pagespeed",
    "gtmetrix",
    // Scanners.
    "zgrab",
    "nmap",
    "masscan",
    "nuclei",
    "censys",
    "shodan",
    "netcraft",
    "expanse",
    "leakix",
    "l9explore",
    "l9tcpid",
    "sqlmap",
    "nikto",
    "wpscan",
];

/// Words that hold a name of the list and are no bot: a make of phone (Cubot) is named like one.
const NOT_BOTS: &[&str] = &["cubot"];

/// Whether `agent`, a request's User-Agent, is a bot's, by the rule in the module's words. An
/// empty one is.
pub fn is_bot(agent: &str) -> bool {
    let agent = agent.trim();
    if agent.is_empty() {
        return true;
    }
    let mut lower = agent.to_ascii_lowercase();
    for word in NOT_BOTS {
        lower = lower.replace(word, "");
    }
    NAMES.iter().any(|name| lower.contains(name))
        || !(lower.starts_with("mozilla/") || lower.starts_with("opera/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// User-Agents of people's browsers, as they arrive: a computer, a phone, a tablet; the
    /// browsers of Russia's players, and the browsers inside other apps.
    const PEOPLE: &[&str] = &[
        // Chrome, Edge, Firefox, Opera, Yandex Browser and Brave on Windows.
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 Edg/120.0.0.0",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 OPR/106.0.0.0",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/118.0.0.0 YaBrowser/23.11.0.0 Safari/537.36",
        // macOS, Linux, an iPhone, an iPad, Android phones, Samsung Internet.
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.2 Safari/605.1.15",
        "Mozilla/5.0 (X11; Linux x86_64; rv:120.0) Gecko/20100101 Firefox/120.0",
        "Mozilla/5.0 (iPhone; CPU iPhone OS 17_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.2 Mobile/15E148 Safari/604.1",
        "Mozilla/5.0 (iPad; CPU OS 17_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/120.0.6099.119 Mobile/15E148 Safari/604.1",
        "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36",
        "Mozilla/5.0 (Linux; Android 13; SAMSUNG SM-S918B) AppleWebKit/537.36 (KHTML, like Gecko) SamsungBrowser/23.0 Chrome/115.0.0.0 Mobile Safari/537.36",
        // A make of phone named like a bot.
        "Mozilla/5.0 (Linux; Android 12; CUBOT KINGKONG 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/119.0.0.0 Mobile Safari/537.36",
        // Old Opera, which says `Opera/`, and Opera Mini.
        "Opera/9.80 (Windows NT 6.1; WOW64) Presto/2.12.388 Version/12.16",
        "Opera/9.80 (Android; Opera Mini/36.2.2254/119.132; U; en) Presto/2.12.423 Version/12.16",
        // The browsers inside Instagram, Facebook and Twitter, where people open links too.
        "Mozilla/5.0 (iPhone; CPU iPhone OS 17_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/21B74 Instagram 312.1.0.34.111 (iPhone13,2; iOS 17_1; en_US; en-US; scale=3.00; 1170x2532; 548446729)",
        "Mozilla/5.0 (Linux; Android 12; SM-G991B Build/SP1A.210812.016; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/120.0.6099.43 Mobile Safari/537.36 [FB_IAB/FB4A;FBAV/443.0.0.34.108;]",
        "Mozilla/5.0 (iPhone; CPU iPhone OS 17_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 Twitter for iPhone",
    ];

    /// What is none: crawlers, previewers, libraries, tools, headless browsers, monitors, scanners.
    const BOTS: &[&str] = &[
        // Search engines' crawlers.
        "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
        "Mozilla/5.0 (Linux; Android 6.0.1; Nexus 5X Build/MMB29P) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.6099.71 Mobile Safari/537.36 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
        "Mozilla/5.0 (compatible; bingbot/2.0; +http://www.bing.com/bingbot.htm)",
        "Mozilla/5.0 (compatible; YandexBot/3.0; +http://yandex.com/bots)",
        "Mozilla/5.0 (compatible; YandexImages/3.0; +http://yandex.com/bots)",
        "DuckDuckBot/1.1; (+http://duckduckgo.com/duckduckbot.html)",
        "Mozilla/5.0 (compatible; Baiduspider/2.0; +http://www.baidu.com/search/spider.html)",
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_5) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/13.1.1 Safari/605.1.15 (Applebot/0.1; +http://www.apple.com/go/applebot)",
        "Mozilla/5.0 (compatible; Yahoo! Slurp; http://help.yahoo.com/help/us/ysearch/slurp)",
        "Mozilla/5.0 (compatible; Mail.RU_Bot/2.0; +http://go.mail.ru/help/robots)",
        "Mozilla/5.0 (compatible; Yeti/1.1; +http://naver.me/spd)",
        // SEO crawlers and the crawlers of AI companies.
        "Mozilla/5.0 (compatible; AhrefsBot/7.0; +http://ahrefs.com/robot/)",
        "Mozilla/5.0 (compatible; SemrushBot/7~bl; +http://www.semrush.com/bot.html)",
        "Mozilla/5.0 (Linux; Android 7.0;) AppleWebKit/537.36 (KHTML, like Gecko) Mobile Safari/537.36 (compatible; PetalBot;+https://webmaster.petalsearch.com/site/petalbot)",
        "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; GPTBot/1.0; +https://openai.com/gptbot)",
        "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; ClaudeBot/1.0; +claudebot@anthropic.com)",
        // Link previewers: Discord, Telegram, Slack, Twitter, Facebook, WhatsApp, LinkedIn, VK.
        "Mozilla/5.0 (compatible; Discordbot/2.0; +https://discordapp.com)",
        "TelegramBot (like TwitterBot)",
        "Slackbot-LinkExpanding 1.0 (+https://api.slack.com/robots)",
        "Slack-ImgProxy (+https://api.slack.com/robots)",
        "Twitterbot/1.0",
        "facebookexternalhit/1.1 (+http://www.facebook.com/externalhit_uatext.php)",
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/13.0.3 Safari/605.1.15 facebookexternalhit/1.1 Facebot Twitterbot/1.0",
        "WhatsApp/2.23.20.0 A",
        "LinkedInBot/1.0 (compatible; Mozilla/5.0; Apache-HttpClient +http://www.linkedin.com)",
        "Mozilla/5.0 (compatible; vkShare; +http://vk.com/dev/Share)",
        "Mozilla/5.0 (Windows NT 6.1; WOW64) AppleWebKit/534+ (KHTML, like Gecko) BingPreview/1.0b",
        // HTTP libraries and command-line tools.
        "curl/8.5.0",
        "Wget/1.21.4",
        "python-requests/2.31.0",
        "Python-urllib/3.11",
        "Mozilla/5.0 (compatible; aiohttp/3.9.1 Python/3.11)",
        "Go-http-client/1.1",
        "Go-http-client/2.0",
        "okhttp/4.12.0",
        "Java/17.0.9",
        "Apache-HttpClient/4.5.14 (Java/17.0.9)",
        "node-fetch/1.0 (+https://github.com/bitinn/node-fetch)",
        "axios/1.6.2",
        "node",
        "Deno/1.39.0",
        "PostmanRuntime/7.36.0",
        "HTTPie/3.2.2",
        "libwww-perl/6.72",
        "reqwest/0.12.5",
        "Dalvik/2.1.0 (Linux; U; Android 12; SM-G991B Build/SP1A.210812.016)",
        // The app's own User-Agent is no browser's either: the app asks its own questions of the
        // service, which counts it elsewhere.
        "PoE2-Oracle/0.2.8",
        // Headless browsers and test drivers.
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/120.0.0.0 Safari/537.36",
        "Mozilla/5.0 (Unknown; Linux x86_64) AppleWebKit/538.1 (KHTML, like Gecko) PhantomJS/2.1.1 Safari/538.1",
        // Monitors, page-speed tests and probes.
        "Mozilla/5.0+(compatible; UptimeRobot/2.0; http://www.uptimerobot.com/)",
        "Pingdom.com_bot_version_1.4_(http://www.pingdom.com/)",
        "Mozilla/5.0 (Linux; Android 11; moto g power (2022)) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/109.0.0.0 Mobile Safari/537.36 Chrome-Lighthouse",
        "kube-probe/1.28",
        "Blackbox Exporter/0.24.0",
        // Scanners.
        "Mozilla/5.0 zgrab/0.x",
        "Mozilla/5.0 (compatible; Nmap Scripting Engine; https://nmap.org/book/nse.html)",
        "Mozilla/5.0 (compatible; CensysInspect/1.1; +https://about.censys.io/)",
        // Nothing, or nothing but blanks.
        "",
        "   ",
    ];

    #[test]
    fn a_browser_is_no_bot() {
        for agent in PEOPLE {
            assert!(!is_bot(agent), "{agent}");
        }
    }

    #[test]
    fn crawlers_previewers_libraries_tools_and_the_missing_are_bots() {
        for agent in BOTS {
            assert!(is_bot(agent), "{agent:?}");
        }
    }

    #[test]
    fn the_case_of_a_name_does_not_matter() {
        for agent in [
            "mozilla/5.0 (compatible; GOOGLEBOT/2.1)",
            "CURL/8.5.0",
            "Mozilla/5.0 (X11; Linux x86_64) HEADLESSCHROME/120.0.0.0",
        ] {
            assert!(is_bot(agent), "{agent}");
        }
        // The prefix of a browser's User-Agent too.
        assert!(!is_bot(
            "MOZILLA/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0"
        ));
    }
}
