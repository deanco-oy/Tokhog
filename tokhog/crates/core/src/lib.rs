//! Reads the usage logs that AI coding tools keep on this computer and adds up
//! tokens and estimated cost. Nothing here opens a network connection;
//! only the optional crates `tokhog-cursor` and `tokhog-ask` can.

mod cache;
mod estimate;
mod event;
mod events;
mod kept;
mod limits;
mod live;
mod monitor;
mod num;
mod price;
mod projects;
mod reach;
mod read;
mod report;
mod scan;
mod sessions;
mod sources;
mod story;
mod told;

pub use estimate::CommandCodePlan;
pub use event::{Speed, Tokens};
pub use limits::{Forecast, Limit, Window};
pub use live::{Live, Period, Snapshot, Usage, WhatIf};
pub use price::Prices;
pub use projects::Project;
pub use monitor::{Monitor, Status};
pub use report::{Filter, GroupBy, Report, Row, Totals, build};
pub use scan::{Deleted, Options, Progress, ScanStats, Scanner};
pub use sessions::{Budget, Session, budget};
pub use sources::{Env, Tool, cursor::{cursor_export, cursor_has_usage}};
pub use story::{Story, StoryDay, StoryYear};
pub use told::Answer;
