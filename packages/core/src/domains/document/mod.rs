//! `document`: reading the text of users' PDFs in the background, so models can search it and
//! those that take no PDFs can still read them (docs/adr/012-optional-rag.md).

mod embedding;
mod embeddings;
mod entities;
mod ports;
mod scan;
mod service;

pub use crate::domains::document::embedding::{EmbeddingModel, ModelTag, NewEmbedding};
pub use crate::domains::document::embeddings::{EmbeddingStatus, Embeddings};
pub use crate::domains::document::entities::Document;
pub use crate::domains::document::ports::{
    DocumentReader, DocumentRepository, EmbeddingGateway, EmbeddingTarget, EmbeddingWork,
    ScanRepository, VectorRepository,
};
pub use crate::domains::document::scan::{NewScans, ScanModel, ScanWork, Scans};
pub use crate::domains::document::service::DocumentService;
