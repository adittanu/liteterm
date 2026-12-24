//! The editor for notes: formatted text over Markdown.

pub mod body;
mod caret;
mod clip;
mod code;
mod doc;
pub mod draw;
mod edit;
mod fit;
mod inline;
mod parse;
pub mod pictures;
mod tree;
mod typing;
mod write;

#[cfg(test)]
mod tests;

pub use body::{Body, Which};
pub use doc::{Kind, Look};
pub use edit::Tr;
