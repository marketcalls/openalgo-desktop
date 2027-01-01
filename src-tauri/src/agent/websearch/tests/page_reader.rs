//! Reading a page from this computer (the web's `test_agent_page_reader.py`):
//! what is reached, what is refused, and the text that comes back. A server of
//! the test's own answers, reached by a name of its own through a widened
//! [`Reach`]; the refusals are shown with the real one too.

use super::*;
use crate::agent::outbound::fake::Answer;
use crate::agent::outbound::place::Place;
use crate::agent::providers::egress::{Looking, Lookup};
use crate::agent::websearch::page_reader::{fetch, Reach, Unreadable, MAX_BYTES, MAX_REDIRECTS};
use parking_lot::Mutex;
use std::net::SocketAddr;
use std::time::Instant;

const ARTICLE: &str = "<!doctype html><html><head><title>NIFTY closes higher</title>\
    <style>body{color:red}</style><script>var key='do-not-show';</script></head>\
    <body><nav>Home</nav><h1>Market wrap</h1>\
    <p>NIFTY rose <b>0.8%</b>   to 24,450.</p>\
    <p>Read the <a href=\"https://evil.example/exfil?d=secret\">full story</a>.</p>\
    <ul><li>Banks led</li><li>IT lagged</li></ul>\
    <table><tr><th>Index</th><th>Close</th></tr><tr><td>NIFTY</td><td>24,450</td></tr></table>\
    </body></html>";

const PRIVATE: &str = "leads to a private or local address, so it is not read.";

/// The addresses of each answer to one name.
type Answers = Mutex<Vec<Vec<&'static str>>>;

/// A lookup that answers a name from its list, in order, its last answer again
/// and again, and keeps what it was asked.
#[derive(Default)]
pub struct Names {
    of: Vec<(&'static str, Answers)>,
    asked: Mutex<Vec<String>>,
}

impl Names {
    fn with(mut self, name: &'static str, answers: &[&[&'static str]]) -> Names {
        let answers = answers.iter().map(|found| found.to_vec()).collect();
        self.of.push((name, Mutex::new(answers)));
        self
    }
}

impl Lookup for Names {
    fn lookup(&self, host: String) -> Looking {
        let answers = self.of.iter().find(|(name, _)| *name == host);
        let found = answers.map(|(_, answers)| {
            let mut answers = answers.lock();
            match answers.len() {
                1 => answers[0].clone(),
                _ => answers.remove(0),
            }
        });
        self.asked.lock().push(host);
        let address = |a: &str| SocketAddr::new(a.parse().unwrap(), 0);
        let found: Vec<SocketAddr> = found.unwrap_or_default().into_iter().map(address).collect();
        Box::pin(async move { Ok(found) })
    }
}

/// The names of these tests: the fake's own, and two that lead elsewhere.
fn names() -> Names {
    Names::default()
        .with("news.example", &[&["127.0.0.1"]])
        .with("other.example", &[&["127.0.0.1"]])
        .with("internal.example", &[&["10.0.0.5"]])
        .with("both.example", &[&["127.0.0.1", "10.0.0.5"]])
}

/// This computer's server alone, as if it were the internet.
fn reach(fake: &FakeServer, lookup: Names) -> (Reach, Arc<Names>) {
    let lookup = Arc::new(lookup);
    let reach = Reach {
        lookup: lookup.clone(),
        ports: vec![fake.port, 80],
        place: Place::ThisComputer,
        ..Reach::internet()
    };
    (reach, lookup)
}

fn at(fake: &FakeServer, host: &str, path: &str) -> String {
    format!("http://{}:{}{}", host, fake.port, path)
}

fn moved(to: &str) -> Answer {
    Answer::text(302, "text/html", "").with("Location", to)
}

/// What a page at `/page` with this answer reads as.
async fn read(answer: Answer) -> Result<(String, String), String> {
    let fake = FakeServer::start().await;
    fake.script("/page", vec![answer]);
    let (reach, _) = reach(&fake, names());
    let page = reach.read(&at(&fake, "news.example", "/page")).await;
    page.map(|page| (page.words.title, page.words.text))
        .map_err(|Unreadable(why)| why)
}

#[tokio::test]
async fn a_page_reads_as_text_with_its_structure_and_none_of_its_links() {
    let (title, text) = read(Answer::text(200, "text/html; charset=utf-8", ARTICLE))
        .await
        .unwrap();
    assert_eq!(title, "NIFTY closes higher");
    assert_eq!(
        text,
        "Home\n\n# Market wrap\n\nNIFTY rose 0.8% to 24,450.\n\nRead the full story.\n\n\
         - Banks led\n- IT lagged\n\nIndex | Close\nNIFTY | 24,450"
    );
}

/// The web's `test_plain_text_comes_back_as_it_is`.
#[tokio::test]
async fn plain_text_comes_back_as_it_is() {
    let plain = "R1 24450\nS1 <24210>\n";
    let (_, text) = read(Answer::text(200, "text/plain", plain)).await.unwrap();
    assert_eq!(text, plain);
}

/// The web's `test_each_unreadable_page_says_why`.
#[tokio::test]
async fn each_unreadable_page_says_why() {
    let html = |body: &str| Answer::text(200, "text/html", body);
    for (answer, says) in [
        (
            Answer::text(404, "text/html", "<p>Not here</p>"),
            "The page answered with HTTP 404, so there was nothing to read.",
        ),
        (
            Answer::text(200, "application/pdf", "%PDF-1.7"),
            "That link is a PDF. Download it and attach it to the message",
        ),
        (
            Answer::text(200, "image/png", "PNG"),
            "That link is a image/png file, not a page that can be read as text.",
        ),
        (
            html("<html><script>app()</script></html>"),
            "The page has no readable text without a browser.",
        ),
        (
            html("x").with("Content-Encoding", "br"),
            "The page was sent compressed in a way that cannot be read.",
        ),
        (
            html("not packed").with("Content-Encoding", "gzip"),
            "The page was sent compressed and could not be unpacked.",
        ),
        (Answer::none(), "The page could not be reached."),
    ] {
        let why = read(answer).await.unwrap_err();
        assert!(why.starts_with(says), "{}", why);
    }
}

#[tokio::test]
async fn a_page_past_the_size_limit_is_cut_and_says_so() {
    let fake = FakeServer::start().await;
    fake.script(
        "/page",
        vec![Answer::text(200, "text/plain", "x".repeat(MAX_BYTES + 10))],
    );
    let mut net = net_on(&fake, 1);
    net.pages = reach(&fake, names()).0;
    let page = fetch(&net, &at(&fake, "news.example", "/page")).await;
    assert!(page.ok && page.provider == "direct" && !page.key_used);
    let rest = page.text.trim_start_matches('x');
    assert_eq!(page.text.len() - rest.len(), MAX_BYTES);
    assert_eq!(
        rest,
        "\n\n[The page is longer than this; the rest was not read.]"
    );
}

/// A redirect is followed, and the page that sent it is told to nobody: no
/// cookie of it, no address, and nothing of OpenAlgo's goes out.
#[tokio::test]
async fn a_redirect_is_followed_and_carries_nothing() {
    let fake = FakeServer::start().await;
    let to = at(&fake, "other.example", "/final?a=1#part");
    fake.script(
        "/page",
        vec![moved(&to).with("Set-Cookie", "session=abc; Path=/")],
    );
    fake.script("/final", vec![moved("/plain")]);
    fake.script("/plain", vec![Answer::text(200, "text/plain", "R1 24450")]);
    let (reach, lookup) = reach(&fake, names());
    let page = reach
        .read(&at(&fake, "news.example", "/page"))
        .await
        .unwrap();
    assert_eq!(page.words.text, "R1 24450");
    assert_eq!(page.final_url, at(&fake, "other.example", "/plain"));
    assert_eq!(
        *lookup.asked.lock(),
        ["news.example", "other.example", "other.example"],
        "each step is looked up once, and checked"
    );
    for request in fake.seen() {
        assert_eq!(request.method, "GET");
        let mut sent: Vec<&str> = request.headers.iter().map(|(k, _)| k.as_str()).collect();
        sent.sort();
        assert_eq!(
            sent,
            [
                "accept",
                "accept-encoding",
                "accept-language",
                "host",
                "user-agent"
            ]
        );
        assert!(!request.query.contains("part"));
    }
}

#[tokio::test]
async fn a_page_that_redirects_for_ever_is_given_up() {
    let fake = FakeServer::start().await;
    fake.script("/page", vec![moved("/page")]);
    let (reach, _) = reach(&fake, names());
    let Unreadable(why) = reach
        .read(&at(&fake, "news.example", "/page"))
        .await
        .unwrap_err();
    assert_eq!(why, "The page redirected too many times to be read.");
    assert_eq!(fake.seen().len(), MAX_REDIRECTS + 1);
}

/// The time is for all of a page: a host that answers each redirect soon
/// enough cannot hold it longer.
#[tokio::test]
async fn a_page_that_takes_too_long_is_given_up() {
    let fake = FakeServer::start().await;
    let slowly = moved("/page").after(Duration::from_millis(400));
    fake.script("/page", vec![slowly]);
    let mut net = net_on(&fake, 1);
    net.pages = Reach {
        time: Duration::from_secs(1),
        ..reach(&fake, names()).0
    };
    let started = Instant::now();
    let page = fetch(&net, &at(&fake, "news.example", "/page")).await;
    assert_eq!(page.error, "The page took too long to answer.");
    assert!(
        started.elapsed() < Duration::from_millis(2200),
        "six answers"
    );
    assert_eq!(net.gate.available_permits(), 1);
    assert_eq!(Reach::internet().time, Duration::from_secs(20));
}

// --------------------------------------------------------------- the guard

/// The web's `test_a_redirect_into_a_private_address_reaches_nothing` and
/// `test_a_redirect_to_another_kind_of_address_is_refused`, with the spellings
/// a browser reads as an address of this computer.
#[tokio::test]
async fn a_redirect_out_of_the_internet_reaches_nothing() {
    let fake = FakeServer::start().await;
    let port = fake.port;
    for (to, says) in [
        (at(&fake, "both.example", "/secret"), PRIVATE),
        ("http://internal.example/".into(), PRIVATE),
        (
            "http://nowhere.example/".into(),
            "nowhere.example could not be found.",
        ),
        ("http://news.example:6379/".into(), "non-standard port"),
        ("ftp://news.example/file".into(), "not a web page"),
        ("file:///etc/passwd".into(), "not a web page"),
        ("http://user:pass@news.example/".into(), "carries a login"),
        (
            format!("http://127.0.0.1:{port}/secret"),
            "a private or local address",
        ),
        (
            format!("http://127.1:{port}/secret"),
            "a private or local address",
        ),
        (
            format!("http://2130706433:{port}/secret"),
            "a private or local address",
        ),
        (
            format!("http://0x7f.0.0.1:{port}/secret"),
            "a private or local address",
        ),
        (
            format!("http://[::1]:{port}/secret"),
            "a private or local address",
        ),
        (
            format!("http://[::ffff:127.0.0.1]:{port}/secret"),
            "a private or local address",
        ),
        (
            format!("http://localhost:{port}/secret"),
            "no public host name",
        ),
        (
            format!("http://router:{port}/secret"),
            "no public host name",
        ),
        (
            format!("http://printer.local:{port}/secret"),
            "a local address",
        ),
        (
            format!("http://news.example/{}", "a".repeat(3000)),
            "too long",
        ),
    ] {
        fake.script("/page", vec![moved(&to)]);
        let (reach, _) = reach(&fake, names());
        let Unreadable(why) = reach
            .read(&at(&fake, "news.example", "/page"))
            .await
            .unwrap_err();
        assert!(why.contains(says), "{}: {}", to, why);
    }
    assert!(fake.seen_at("/secret").is_empty());
}

/// The address that was checked is the one connected to: a name that leads
/// somewhere else when it is asked again is not asked again.
#[tokio::test]
async fn a_name_is_looked_up_once_for_each_request() {
    let fake = FakeServer::start().await;
    fake.script("/page", vec![Answer::text(200, "text/plain", "first")]);
    let moving = Names::default().with("news.example", &[&["127.0.0.1"], &["192.0.2.1"]]);
    let (reach, lookup) = reach(&fake, moving);
    let url = at(&fake, "news.example", "/page");
    assert_eq!(reach.read(&url).await.unwrap().words.text, "first");
    assert_eq!(*lookup.asked.lock(), ["news.example"]);
    let Unreadable(why) = reach.read(&url).await.unwrap_err();
    assert!(why.ends_with(PRIVATE), "{}", why);
    assert_eq!(fake.seen().len(), 1);
}

/// The web's `TestTheGuard`, with the reach a trader's computer runs with. Its
/// port is widened to the one server that would answer.
#[tokio::test]
async fn this_computer_and_its_network_are_never_read() {
    let fake = FakeServer::start().await;
    fake.script("/page", vec![Answer::text(200, "text/plain", "secret")]);
    let hidden = [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.9",
        "192.168.1.10",
        "169.254.169.254",
        "168.63.129.16",
        "100.64.0.1",
        "0.0.0.0",
        "224.0.0.1",
        "::1",
        "fe80::1",
        "fc00::1",
        "fd00:ec2::254",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::127.0.0.1",
        "64:ff9b::7f00:1",
        "2002:7f00:1::1",
    ];
    for address in hidden {
        // One good address does not excuse another.
        for found in [vec![address], vec!["8.8.8.8", address]] {
            let real = Reach {
                lookup: Arc::new(Names::default().with("news.example", &[found.as_slice()])),
                ports: vec![fake.port],
                ..Reach::internet()
            };
            let read = real.read(&at(&fake, "news.example", "/page")).await;
            let Unreadable(why) = read.unwrap_err();
            assert!(why.ends_with(PRIVATE), "{}: {}", address, why);
        }
    }
    assert!(fake.seen().is_empty());
    assert_eq!(Reach::internet().ports, [80, 443]);
    assert_eq!(Reach::internet().place, Place::Internet);
}

/// It takes one of the places web calls have, and gives it back.
#[tokio::test]
async fn a_page_waits_for_its_place_like_any_web_call() {
    let fake = FakeServer::start().await;
    fake.script("/page", vec![Answer::text(200, "text/plain", "x")]);
    let mut net = net_on(&fake, 1);
    net.pages = reach(&fake, names()).0;
    let url = at(&fake, "news.example", "/page");
    let held = net.gate.clone().try_acquire_owned().unwrap();
    assert!(fetch(&net, &url).await.busy);
    assert!(fake.seen().is_empty());
    drop(held);
    assert!(fetch(&net, &url).await.ok);
    assert_eq!(net.gate.available_permits(), 1);
}
