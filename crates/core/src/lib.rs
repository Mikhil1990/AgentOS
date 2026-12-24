//! Shared by the evaluation harness and the agent service (D49, D62): the action vocabulary, the
//! call parser, what the model is shown, the result types, and the model client.

pub mod chat;
pub mod format;
pub mod parse;
pub mod render;
pub mod server;
pub mod stream;
pub mod types;
pub mod vocab;
