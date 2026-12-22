use super::*;
use crate::parse::{Fault, Files, ParseReleases};
use diffwire_core::{Adapter, Catalog, Source};
use std::{fmt::Write, time::Instant};

/// Lets the test program be started as a worker, as the app can. Its own `main` would run the
/// tests, so this goes in the list of functions that Windows calls before that.
#[cfg(windows)]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static WORKER_ENTRY: extern "C" fn() = {
    extern "C" fn enter() {
        run_if_worker();
    }
    enter
};

/// Ends a hang sooner than the app does, but leaves time for a busy computer.
const SHORT_DEADLINE: Duration = Duration::from_secs(4);

async fn worker_id(slot: &Slot) -> u32 {
    slot.0.lock().await.as_ref().unwrap().id()
}

fn is_running(id: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_TIMEOUT},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    // SAFETY: the handle is checked, used and closed here only.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
        if process.is_null() {
            return false;
        }
        let running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        CloseHandle(process);
        running
    }
}

async fn assert_ended(id: u32) {
    let start = Instant::now();
    while is_running(id) {
        assert!(start.elapsed() < Duration::from_secs(5), "{id} still runs");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_fault_fails_only_its_own_job_and_leaves_no_process() {
    let parser = Parser::isolated(SHORT_DEADLINE);
    let run = async |fault| parser.batch(Lane::Refresh).run(fault).await;
    assert_eq!(run(Fault::None).await.unwrap(), "fine");
    let mut worker = worker_id(&parser.refresh).await;
    // A worker that is fine keeps its place.
    run(Fault::None).await.unwrap();
    assert_eq!(worker_id(&parser.refresh).await, worker);
    for (fault, message) in [
        (Fault::StackOverflow, "nested too deeply"),
        (Fault::Hang, "too long to read"),
        (Fault::MemoryBomb, "too much memory"),
        (Fault::Panic, "failed unexpectedly"),
        (Fault::MalformedReply, "no usable result"),
        (Fault::OversizedReply, "no usable result"),
    ] {
        let start = Instant::now();
        let failure = run(fault).await.unwrap_err();
        println!("{fault:?} took {:?}", start.elapsed());
        assert!(failure.message.contains(message), "{fault:?}: {failure:?}");
        assert_ended(worker).await;
        assert_eq!(run(Fault::None).await.unwrap(), "fine");
        worker = worker_id(&parser.refresh).await;
    }
    drop(parser);
    assert_ended(worker).await;
}

#[tokio::test]
async fn a_worker_that_was_ended_while_idle_costs_no_job() {
    let parser = Parser::isolated(DEADLINE);
    let run = async |fault| parser.batch(Lane::Refresh).run(fault).await;
    run(Fault::None).await.unwrap();
    // Ended long before the next job, and just before it.
    for ended_first in [true, false] {
        let worker = worker_id(&parser.refresh).await;
        parser.refresh.0.lock().await.as_mut().unwrap().kill();
        if ended_first {
            assert_ended(worker).await;
        }
        assert_eq!(run(Fault::None).await.unwrap(), "fine");
        assert_ne!(worker_id(&parser.refresh).await, worker);
    }
}

/// Only a job that its worker never began is tried again.
#[tokio::test]
async fn a_worker_tells_whether_it_began_its_last_job() {
    let request = |fault: Fault| serde_json::to_vec(&Request::from(fault)).unwrap();
    let mut worker = Worker::start().await.unwrap();
    worker.ask(&request(Fault::None), DEADLINE).await.unwrap();
    let stopped = worker.ask(&request(Fault::Panic), DEADLINE).await;
    assert_eq!(stopped.unwrap_err(), Stopped::Crashed(Crash::Other));
    assert!(worker.started_job());
    let stopped = worker.ask(&request(Fault::None), DEADLINE).await;
    assert!(matches!(stopped, Err(Stopped::Crashed(_))), "{stopped:?}");
    assert!(!worker.started_job());
}

#[tokio::test]
async fn a_batch_gives_up_after_one_deadline_and_holds_up_nobody_else() {
    let parser = Parser::isolated(SHORT_DEADLINE);
    let batch = parser.batch(Lane::Refresh);
    let start = Instant::now();
    let hang = async {
        let first = batch.run(Fault::Hang).await.unwrap_err();
        let second = batch.run(Fault::None).await.unwrap_err();
        assert_eq!(first.message, second.message);
        start.elapsed()
    };
    let user = async {
        parser.batch(Lane::User).run(Fault::None).await.unwrap();
        start.elapsed()
    };
    let (hang, user) = tokio::join!(hang, user);
    assert!(hang < 2 * SHORT_DEADLINE, "{hang:?}");
    assert!(user < hang, "{user:?}");
    parser.batch(Lane::Refresh).run(Fault::None).await.unwrap();
}

#[tokio::test]
async fn a_cancelled_job_takes_its_worker_with_it() {
    let parser = Parser::isolated(DEADLINE);
    parser.batch(Lane::User).run(Fault::None).await.unwrap();
    let worker = worker_id(&parser.user).await;
    let batch = parser.batch(Lane::User);
    let hang = tokio::time::timeout(Duration::from_millis(100), batch.run(Fault::Hang));
    assert!(hang.await.is_err());
    assert_ended(worker).await;
    parser.batch(Lane::User).run(Fault::None).await.unwrap();
}

fn parse_job(source: &Source, raw: &str) -> ParseReleases {
    let mut files = Files::default();
    if source.adapter == Adapter::GithubDirChangelogs {
        files.blobs.insert("1.0.0.md".into(), "sha".into());
    }
    let details = include_str!("../../tests/fixtures/antigravity-ide-details.json");
    files.details.insert("ide".into(), details.into());
    ParseReleases {
        source: source.clone(),
        base: source.fetch_url().unwrap(),
        raw: raw.into(),
        files,
        now: "2026-12-20T12:00:00Z".parse().unwrap(),
        seen: Some(Default::default()),
    }
}

/// Every source reads every fixture, which covers all adapters, filters and failures.
#[tokio::test]
async fn workers_read_the_fixtures_like_the_parser_itself() {
    let isolated = Parser::isolated(DEADLINE);
    let direct = Parser::default();
    let sources = Catalog::bundled().unwrap().sources;
    let mut found = 0;
    for file in std::fs::read_dir("tests/fixtures").unwrap() {
        let raw = std::fs::read_to_string(file.unwrap().path()).unwrap();
        for source in &sources {
            let mut outputs = Vec::new();
            for parser in [&isolated, &direct] {
                let batch = parser.batch(Lane::Refresh);
                let mut output = String::new();
                match batch.run(parse_job(source, &raw)).await {
                    Ok(parsed) => {
                        write!(output, "{:?} {:?}", parsed.seen, parsed.partial_days).unwrap();
                        let releases = parsed.into_releases();
                        found += releases.len();
                        write!(output, "{releases:?}").unwrap();
                    }
                    Err(failure) => write!(output, "{failure:?}").unwrap(),
                }
                outputs.push(output);
            }
            assert_eq!(outputs[0], outputs[1], "{}", source.id);
        }
    }
    assert!(found > 200, "{found}");
}

/// A feed item with this body, for a source that keeps every entry.
fn feed_job(body: &str) -> ParseReleases {
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = Adapter::RssAtom;
    source.repo = None;
    source.url = Some("https://example.org/feed".into());
    source.product_filter = None;
    let raw = format!(
        "<rss version=\"2.0\"><channel><title>t</title><item><title>N</title>\
         <description><![CDATA[{body}]]></description></item></channel></rss>"
    );
    parse_job(&source, &raw)
}

/// The parser repeats a formatting tag that was left open in every later block.
#[tokio::test]
async fn markup_that_grows_without_limit_stops_its_worker_and_nothing_else() {
    let parser = Parser::isolated(SHORT_DEADLINE);
    let distinct: String = (0..4_000).map(|n| format!("<b id={n}>")).collect();
    let bomb = format!("<p>{distinct}{}", "c<p>".repeat(1_000_000));
    let batch = parser.batch(Lane::Refresh);
    let failure = batch.run(feed_job(&bomb)).await.err().unwrap();
    assert!(failure.message.starts_with("Skipped"), "{failure:?}");
    let parsed = parser.batch(Lane::Refresh).run(feed_job("<p>Fine")).await;
    assert_eq!(parsed.unwrap().into_releases()[0].body_plain, "Fine");
}

/// `cargo test -p diffwire-sources worker_overhead -- --ignored --nocapture`
#[tokio::test]
#[ignore = "prints timings"]
async fn worker_overhead() {
    let median = |mut times: Vec<Duration>| {
        times.sort();
        times[times.len() / 2]
    };
    let timed = async |parser: &Parser, job: ParseReleases| {
        let start = Instant::now();
        let _ = parser.batch(Lane::Refresh).run(job).await;
        start.elapsed()
    };
    let mut cold = Vec::new();
    for _ in 0..20 {
        cold.push(timed(&Parser::isolated(DEADLINE), feed_job("<p>Fine")).await);
    }
    println!("cold start: {:?}", median(cold));
    let isolated = Parser::isolated(DEADLINE);
    let direct = Parser::default();
    for (name, body) in [
        ("1 word", "<p>Fine".to_owned()),
        ("1 MiB", "<p>Some <b>words</b> to read.\n".repeat(1 << 15)),
    ] {
        for (kind, parser) in [("worker", &isolated), ("in process", &direct)] {
            let mut times = Vec::new();
            for _ in 0..15 {
                times.push(timed(parser, feed_job(&body)).await);
            }
            println!("{name}, {kind}: {:?}", median(times));
        }
    }
    let slot = isolated.refresh.0.lock().await;
    let peak = slot.as_ref().unwrap().peak_memory();
    println!("peak memory: {} MiB", peak >> 20);
}
