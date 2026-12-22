//! `retrieval`: search over a user's text files, documents, and chats, for models that look
//! something up instead of getting everything in the prompt. It is full-text search in the
//! database: there are no embeddings and no index service.

mod citation;
mod entities;
mod extension;
mod ports;
mod service;

pub use crate::domains::retrieval::entities::{
    ChatAccess, ChatAccessMode, ChatFilter, ChatPassage, ChatScope, FilePassage, Piece, ReadFrom,
    Reader, page_pieces, section_pieces, text_pieces,
};
pub use crate::domains::retrieval::extension::{
    CITE_NOTE, READ_PAGES, SEARCH_CHATS, SEARCH_FILES, SEARCH_NOTE,
};
pub use crate::domains::retrieval::ports::RetrievalRepository;
pub use crate::domains::retrieval::service::RetrievalService;
