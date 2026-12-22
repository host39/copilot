/// The optional features this process serves. One the build leaves out (its Cargo feature) is off
/// whatever its variable says.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Features {
    /// `FEATURE_MEMORY` (default `true`).
    pub memory: bool,
    /// `FEATURE_RETRIEVAL` (default `true`).
    pub retrieval: bool,
    /// `FEATURE_RAG` (default `false`), only with `retrieval`.
    pub rag: bool,
    /// `FEATURE_SPECIALISTS` (default `true`).
    pub specialists: bool,
    /// `FEATURE_PLUGINS` (default `true`).
    pub plugins: bool,
}

impl Default for Features {
    /// Every feature of the build, except the one an operator turns on.
    fn default() -> Self {
        Self {
            memory: cfg!(feature = "memory"),
            retrieval: cfg!(feature = "retrieval"),
            rag: false,
            specialists: cfg!(feature = "specialists"),
            plugins: cfg!(feature = "plugins"),
        }
    }
}
