//! Finds personal data in files, archives, dumps and repositories, and never
//! shows it.
#![forbid(unsafe_code)]

mod accept;
mod check;
pub mod cli;
mod detect;
mod fault;
mod finding;
mod history;
mod kind;
mod label;
mod memory;
mod open;
mod run;
mod shown;
mod text;
mod window;
