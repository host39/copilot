//! `specialist`: the tools with which a chat hands work to another assistant or an agent, and with
//! which a privileged assistant sets them up. Whoever is asked has its own instructions, model,
//! tools, files, memories, and chat access, and nothing of its caller's
//! (docs/adr/010-specialists-are-projects.md, docs/adr/017-lasting-chats.md).

mod extension;
mod service;

pub use crate::domains::specialist::extension::{
    ASK_SPECIALIST, ASSISTANT_NOTE, CHANGE_SPECIALIST, CREATE_SPECIALIST, SPECIALIST_ANSWER,
    SPECIALIST_NOTE,
};
pub use crate::domains::specialist::service::SpecialistService;
