use std::{fs, io, path::PathBuf, time::Instant};

use fern::{Dispatch, InitError, Output};
use log::{Level, LevelFilter};
use serde::{Deserialize, Serialize};

use crate::event::{Event, EventQueue};

#[derive(Debug, Deserialize)]
pub struct Config {
    pub sinks: Vec<Sink>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Sink {
    /// Omit this sink while the UI controls the terminal.
    Stderr {
        level: LevelFilter,
    },
    Ui {
        level: LevelFilter,
    },
    File {
        path: PathBuf,
        level: LevelFilter,
    },
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Message {
    pub level: Level,
    pub text: String,
    #[serde(skip, default = "Instant::now")]
    pub time: Instant,
}

/// Installs the global logger.
///
/// UI messages enter the shared event queue and are dropped when it is full.
pub fn install(config: Config) -> Result<(), InitError> {
    let mut dispatch = Dispatch::new();
    for sink in config.sinks {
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
