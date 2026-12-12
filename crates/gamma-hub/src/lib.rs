//! # gamma-hub
//!
//! One hub per machine and user owns everything that changes: the projects
//! that are open, their event logs, file watchers, git history, simulation
//! jobs (local and remote) and agent processes. Windows, browser tabs, the
//! MCP server and the CLI are its clients, over HTTP and a WebSocket on the
//! loopback interface, authenticated by a token written to the runtime
//! directory.

pub mod agent;
pub mod api;
pub mod archive;
pub mod config;
pub mod connect;
mod dft;
pub mod discovery;
pub mod events;
mod examples;
pub mod films;
pub mod git;
pub mod jobs;
pub mod pdk;
pub mod projects;
pub mod remote;
pub mod show;
pub mod state;
pub mod terminal;
pub mod views;
pub mod watch;

pub use discovery::{HubInfo, connect_or_spawn, read_hub_info};
pub use state::Hub;
