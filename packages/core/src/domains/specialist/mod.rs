//! `specialist`: projects that other chats hand work to. A specialist has the instructions,
//! model, tools, files, memories, and chat access of its project and nothing of its caller's
//! (docs/adr/007-one-assistant.md, docs/adr/010-specialists-are-projects.md).

mod entities;
mod extension;
mod ports;
mod service;

pub use crate::domains::specialist::entities::{Specialist, Tier};
pub use crate::domains::specialist::extension::{
    ASK_SPECIALIST, ASSISTANT_NOTE, CHANGE_SPECIALIST, CREATE_SPECIALIST, SPECIALIST_ANSWER,
    SPECIALIST_NOTE,
};
pub use crate::domains::specialist::ports::SpecialistRepository;
pub use crate::domains::specialist::service::{NewRole, SpecialistService};
