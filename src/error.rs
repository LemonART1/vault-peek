use std::fmt;

/// Error that crosses the boundary between core code and the interface.
/// The interface receives the code and picks the translated text itself.
#[derive(Debug, Clone)]
pub struct AppError {
    pub code: &'static str,
    pub detail: Option<String>,
}

impl AppError {
    pub fn new(code: &'static str) -> Self {
        Self { code, detail: None }
    }

    pub fn with_detail(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: Some(detail.into()),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{}: {}", self.code, detail),
            None => write!(f, "{}", self.code),
        }
    }
}

impl std::error::Error for AppError {}

pub type AppResult<T> = Result<T, AppError>;

/// Runs a parser and turns any panic into a normal error so a broken file
/// never takes the process down.
pub fn guard<T>(code: &'static str, f: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(result) => result,
        Err(_) => Err(AppError::new(code)),
    }
}

pub fn io_error(code: &'static str, error: std::io::Error) -> AppError {
    AppError::with_detail(code, error.to_string())
}
