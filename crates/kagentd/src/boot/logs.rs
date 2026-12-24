//! Start-up phase 1: the folders and the logs. Moved from main.rs `run()`.

use crate::paths;

/// What the logs phase made: the paths, and the guard that flushes the log file (held by `run()` to its end).
pub(super) struct Logs {
    pub(super) paths: paths::Paths,
    pub(super) guard: tracing_appender::non_blocking::WorkerGuard,
}

pub(super) fn start() -> anyhow::Result<Logs> {
    let paths = paths::Paths::resolve();
    std::fs::create_dir_all(&paths.config)?;
    std::fs::create_dir_all(&paths.data)?;
    std::fs::create_dir_all(paths.sessions())?;

    // Logs: stderr + <data>/logs/kagentd.log.YYYY-MM-DD (7 days kept).
    let file = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("kagentd.log")
        .max_log_files(7)
        .build(paths.data.join("logs"))?;
    let (file_writer, _log_guard) = tracing_appender::non_blocking(file);
    {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
            .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
            .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(file_writer))
            .init();
    }
    Ok(Logs { paths, guard: _log_guard })
}
