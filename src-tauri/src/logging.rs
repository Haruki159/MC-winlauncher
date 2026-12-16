use std::path::PathBuf;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

/// Directory with the daily rotating log files. Mirrors Tauri's
/// `app_data_dir` (identifier `com.winlauncher.desktop`) so diagnostics live
/// next to the rest of the launcher data on every platform.
pub fn log_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join("com.winlauncher.desktop").join("logs"))
}

/// Initializes structured logging once for the whole process.
///
/// Output goes to stderr and to a daily-rotating file in `<data dir>/logs/`
/// (`winlauncher.log.YYYY-MM-DD`; older files are kept by the rolling appender
/// policy). Set `RUST_LOG` to override the default verbosity.
///
/// The returned guard flushes the non-blocking file writer; keep it alive
/// until the process exits.
pub fn init() -> Option<WorkerGuard> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("winlauncher_lib=debug,tauri=info,warn"));

    let (file_layer, guard) = match log_dir() {
        Some(dir) if std::fs::create_dir_all(&dir).is_ok() => {
            let appender = tracing_appender::rolling::daily(&dir, "winlauncher.log");
            let (writer, guard) = tracing_appender::non_blocking(appender);
            let layer = fmt::layer()
                .with_target(true)
                .with_ansi(false)
                .with_writer(writer);
            (Some(layer), Some(guard))
        }
        _ => (None, None),
    };

    let formatting = fmt::layer().with_target(true).with_ansi(false);

    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(formatting)
        .with(file_layer)
        .try_init();

    install_panic_hook();

    guard
}

/// Logs panics through `tracing` (so they also land in the log file) before
/// the default hook prints them to stderr.
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "unhandled panic");
        default_hook(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_dir_lives_under_the_app_data_identifier() {
        let dir = log_dir().expect("platform data directory");
        let suffix = PathBuf::from("com.winlauncher.desktop").join("logs");
        assert!(
            dir.ends_with(suffix),
            "unexpected log dir: {}",
            dir.display()
        );
    }
}
