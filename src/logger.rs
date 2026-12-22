//! Logging setup and delivery to the terminal, files, or UI.

use fern::{Dispatch, InitError, Output};
use log::{Level, LevelFilter};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf, time::Instant};

use crate::event::{Event, EventQueue};

/// Settings for the process-wide logger.
#[derive(Debug, Deserialize)]
pub struct Config {
    /// Destinations that receive log records.
    pub sink: Vec<Sink>,
}

/// A log destination with its own severity filter.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Sink {
    /// Write to standard error. Omit this sink while the UI controls the terminal.
    Stderr {
        /// Lowest severity accepted by this sink.
        level: LevelFilter,
    },
    /// Publish log records to the event queue.
    Ui {
        /// Lowest severity accepted by this sink.
        level: LevelFilter,
    },
    /// Append log records to a file.
    File {
        /// Path to the log file.
        path: PathBuf,
        /// Lowest severity accepted by this sink.
        level: LevelFilter,
    },
}

/// A transient log message for the UI.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Message {
    /// Severity of the original record.
    pub level: Level,
    /// Formatted message text.
    pub text: String,
    /// In-process timestamp used to expire the message.
    #[serde(skip, default = "Instant::now")]
    pub time: Instant,
}

/// Installs the global logger.
///
/// UI messages enter the shared event queue and are dropped when it is full.
pub fn install(config: Config) -> Result<(), InitError> {
    let mut dispatch = Dispatch::new();
    for sink in config.sink {
        let output = match sink {
            Sink::Stderr { level } => text_sink(level, io::stderr()),
            Sink::File { path, level } => {
                if let Some(parent) = path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                {
                    fs::create_dir_all(parent)?;
                }
                text_sink(level, fern::log_file(path)?)
            }
            Sink::Ui { level } => Dispatch::new().level(level).chain(Output::call(|record| {
                let event = Event::Message {
                    message: Message {
                        level: record.level(),
                        text: record.args().to_string(),
                        time: Instant::now(),
                    },
                };
                EventQueue::global().submit(event);
            })),
        };
        dispatch = dispatch.chain(output);
    }
    dispatch.apply()?;
    Ok(())
}

fn text_sink(level: LevelFilter, output: impl Into<Output>) -> Dispatch {
    Dispatch::new()
        .level(level)
        .format(|out, message, record| {
            out.finish(format_args!("[{}] {}", record.level(), message));
        })
        .chain(output)
}
