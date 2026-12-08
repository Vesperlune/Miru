use crate::apps::shortcuts::monitored_directories;
use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub struct DirWatcherHandle {
    _watcher: RecommendedWatcher,
}

pub fn start_directory_watcher<F>(custom_dirs: &[String], on_change: F) -> Option<DirWatcherHandle>
where
    F: Fn() + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<()>();
    let mut watcher = RecommendedWatcher::new(
        move |res: notify::Result<Event>| {
            if res.is_ok() {
                let _ = tx.send(());
            }
        },
        Config::default(),
    )
    .ok()?;

    let dirs = monitored_directories(custom_dirs);
    for dir in dirs {
        let _ = watcher.watch(&dir, RecursiveMode::Recursive);
    }

    std::thread::Builder::new()
        .name("miru-dir-debounce".to_string())
        .spawn(move || {
            let debounce = Duration::from_millis(1500);
            let mut pending_since: Option<Instant> = None;
            loop {
                let timeout = match pending_since {
                    Some(t) => debounce.saturating_sub(t.elapsed()),
                    None => Duration::from_secs(60),
                };
                match rx.recv_timeout(timeout) {
                    Ok(()) => {
                        pending_since = Some(Instant::now());
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if let Some(t) = pending_since {
                            if t.elapsed() >= debounce {
                                pending_since = None;
                                on_change();
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .ok()?;

    Some(DirWatcherHandle { _watcher: watcher })
}
