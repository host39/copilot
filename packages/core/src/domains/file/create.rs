//! The built-in `create_file` tool: a text file the model writes for the user, saved as a chat
//! file.

use bytes::Bytes;
use serde_json::{Value, json};

use crate::domains::file::entities::{FileOwner, StoredFile};
use crate::domains::file::media::{FileKind, MediaType};
use crate::domains::file::service::FileService;
use crate::domains::tool::{ToolAlias, ToolSpec};
use crate::shared::actor::Actor;
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::ChatId;

pub(crate) const CREATE_FILE: &str = "create_file";

/// What the model is offered.
pub(crate) fn create_file_spec() -> ToolSpec {
    ToolSpec {
        alias: ToolAlias::builtin(CREATE_FILE),
        description: "Give the user a text file to download: Markdown, CSV, JSON, HTML, code, or \
                      another text format. Use it when the user asks for a file, not for text or \
                      code that belongs in the answer. The user sees the file under your answer, \
                      so do not repeat its content."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "description": "The file name with its extension, for example report.md."
                },
                "content": {"type": "string", "description": "The whole content of the file."}
            },
            "required": ["name", "content"],
            "additionalProperties": false
        }),
    }
}

impl FileService {
    /// Runs `create_file` for `chat`. The upload rules apply (size and storage quota).
    pub(crate) async fn create_text(
        &self,
        actor: &Actor,
        chat: ChatId,
        arguments: &Value,
    ) -> DomainResult<StoredFile> {
        let (Some(name), Some(content)) =
            (arguments["name"].as_str(), arguments["content"].as_str())
        else {
            return Err(DomainError::validation(
                "create_file needs name and content as text.",
            ));
        };
        let text = MediaType::detect(name, content.as_bytes())
            .is_ok_and(|media| media.kind() == FileKind::Text);
        if !text {
            return Err(DomainError::validation(
                "create_file writes text files only. Give the name the extension of a text \
                 format, such as .md, .txt, .csv, .json, or .html.",
            ));
        }
        let bytes = Bytes::copy_from_slice(content.as_bytes());
        self.upload(actor, FileOwner::Chat(chat), name, bytes).await
    }
}
