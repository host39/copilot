//! `document`: reading the text of users' PDFs in the background, so models can search it and
//! those that take no PDFs can still read them (docs/adr/012-optional-rag.md).

mod embedding;
mod entities;
mod ports;
mod service;

pub use crate::domains::document::embedding::{EmbeddingModel, NewEmbedding};
pub use crate::domains::document::entities::Document;
pub use crate::domains::document::ports::{
    DocumentReader, DocumentRepository, EmbeddingGateway, EmbeddingTarget,
};
pub use crate::domains::document::service::DocumentService;
