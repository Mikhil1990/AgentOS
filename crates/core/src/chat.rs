//! The conversation between the user, the model and the OS.

/// Who wrote a message of the conversation. `Os` carries results (the chat `tool` role).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Model,
    Os,
}

#[derive(Debug, Clone)]
pub struct Msg {
    pub role: Role,
    pub text: String,
}

/// A model: gets the conversation so far, returns its next turn (text that should hold one call).
/// `Err` is a harness error (for example the server did not answer), not a model failure.
pub trait Model {
    fn turn(&mut self, conversation: &[Msg]) -> Result<String, String>;
}
