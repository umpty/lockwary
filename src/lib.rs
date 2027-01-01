#![forbid(unsafe_code)]

mod accept;
mod check;
mod cli;
mod compare;
mod error;
mod finding;
mod format;
mod json;
mod manifest;
mod model;
mod report;
mod source;
#[cfg(test)]
mod table;
mod text;
mod tomlv;
mod url;
mod value;
mod yaml;

pub use cli::run;
