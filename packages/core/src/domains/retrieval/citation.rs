//! References to passages: `[[1a2b3c4d:14]]` in an answer names piece 14 of a file. The model
//! gets a reference with each passage and writes it after what the passage supports.

use std::collections::HashMap;

use serde_json::Value;

use crate::domains::chat::{Message, Part, ResultContent, Source, ToolStatus};
use crate::domains::file::StoredFile;
use crate::domains::retrieval::extension::{READ_PAGES, SEARCH_FILES};
use crate::shared::ids::{CallId, FileId};

/// Characters of the file's content hash in a reference.
const TAG_CHARS: usize = 8;

/// The reference of a file's piece. It comes from the content, so it stays the same in a copy of
/// the file, for example after a fork.
pub(crate) fn reference(file: &StoredFile, part: u32) -> String {
    format!("{}:{part}", tag(file))
}

pub(crate) fn tag(file: &StoredFile) -> String {
    let hash = file.sha256().iter().take(TAG_CHARS / 2);
    hash.map(|byte| format!("{byte:02x}")).collect()
}

/// The file's tag and the piece of a reference.
pub(crate) fn parse(reference: &str) -> Option<(&str, u32)> {
    let (tag, part) = reference.split_once(':')?;
    let known = tag.len() == TAG_CHARS
        && tag
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    let digits = part.bytes().all(|byte| byte.is_ascii_digit());
    (known && digits).then(|| part.parse().ok().map(|part| (tag, part)))?
}

/// The references an answer names, each once, in order. Double brackets may hold several with
/// commas between them.
fn references(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("]]") else {
            break;
        };
        let named: Vec<&str> = rest[..end].split(',').map(str::trim).collect();
        if named.iter().all(|reference| parse(reference).is_some()) {
            for reference in named {
                if !found.contains(&reference) {
                    found.push(reference);
                }
            }
            rest = &rest[end + 2..];
        }
    }
    found
}

/// The passages the chat's own search tools gave the model, by reference.
fn given(history: &[Message]) -> HashMap<String, Value> {
    let parts = || history.iter().flat_map(Message::parts);
    let calls: Vec<CallId> = parts()
        .filter_map(|part| match part {
            Part::ToolCall(call)
                if call.server_id.is_none()
                    && [SEARCH_FILES, READ_PAGES].contains(&call.tool_name.as_str()) =>
            {
                Some(call.id)
            }
            _ => None,
        })
        .collect();
    let mut given = HashMap::new();
    for part in parts() {
        let Part::ToolResult(result) = part else {
            continue;
        };
        if result.status != ToolStatus::Ok || !calls.contains(&result.call_id) {
            continue;
        }
        for content in &result.content {
            let ResultContent::Text(text) = content else {
                continue;
            };
            let Ok(Value::Object(mut answer)) = serde_json::from_str(text) else {
                continue;
            };
            let Some(Value::Array(passages)) = answer.remove("passages") else {
                continue;
            };
            for passage in passages {
                if let Some(reference) = passage["ref"].as_str() {
                    given.insert(reference.to_owned(), passage);
                }
            }
        }
    }
    given
}

/// The sources `text` names, of the passages `history` holds. One that no search gave, or whose
/// file is not among `files`, is left out.
pub(crate) fn sources(text: &str, history: &[Message], files: &[StoredFile]) -> Vec<Source> {
    let named = references(text);
    if named.is_empty() {
        return Vec::new();
    }
    let given = given(history);
    named
        .into_iter()
        .filter_map(|reference| {
            let passage = given.get(reference)?;
            let (wanted, part) = parse(reference)?;
            let id: Option<FileId> = passage["file_id"].as_str().and_then(|id| id.parse().ok());
            // In a fork the history names the files of the first chat.
            let file = files
                .iter()
                .find(|file| Some(file.id()) == id)
                .or_else(|| files.iter().find(|file| tag(file) == wanted))?;
            Some(Source {
                reference: reference.to_owned(),
                file_id: file.id(),
                name: file.name().to_owned(),
                part,
                page: passage["page"]
                    .as_u64()
                    .and_then(|page| page.try_into().ok()),
                heading: passage["heading"].as_str().map(str::to_owned),
                scanned: passage["scanned"] == true,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_references_once_and_in_order() {
        let text = "One [[1a2b3c4d:14]]. Two [[00000000:2, 1a2b3c4d:14]], three[[1a2b3c4d:3]].";
        assert_eq!(
            references(text),
            ["1a2b3c4d:14", "00000000:2", "1a2b3c4d:3"]
        );
        for other in [
            "[[wiki link]]",
            "[[1a2b3c4d]]",
            "[[1A2B3C4D:1]]",
            "[[1a2b3c4d:x]]",
            "[[1a2b3c4d:+1]]",
            "[[1a2b3c4d:]]",
            "[[1a2b3c4d:99999999999]]",
            "[[1a2b3c4d:1",
            "let a = b[[0]];",
        ] {
            assert!(references(other).is_empty(), "{other}");
        }
        assert_eq!(references("[[x [[1a2b3c4d:1]]"), ["1a2b3c4d:1"]);
    }
}
