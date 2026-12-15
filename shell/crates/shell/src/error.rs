//! Style resolution, value coercion, and the spec arena use the same error
//! type regardless of the VM. The engine converts these errors to script
//! exceptions.

/// An error reported to the script author.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellError(String);

impl ShellError {
    pub fn runtime(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ShellError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ShellError {}

pub type Result<T> = std::result::Result<T, ShellError>;
