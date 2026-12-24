//! `persona`: the assistants and agents that chats are with. Each has its own instructions, files,
//! default model, reasoning, tools, memories, and chat access (docs/adr/017-lasting-chats.md).

mod entities;
mod ports;
mod service;

pub use crate::domains::persona::entities::{Persona, PersonaKind, PersonaParts, Role};
pub use crate::domains::persona::ports::PersonaRepository;
pub(crate) use crate::domains::persona::service::with_persona;
pub use crate::domains::persona::service::{NewPersona, PersonaService, PersonaUpdate};
