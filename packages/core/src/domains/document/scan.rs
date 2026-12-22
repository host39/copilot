//! Reading scanned pages: the text of a page that has none, from a vision model that gets a picture
//! of it.

use std::sync::Arc;

use bytes::Bytes;
use futures_util::StreamExt;

use crate::domains::chat::{FinishReason, Role};
use crate::domains::document::ports::{DocumentReader, ScanRepository};
use crate::domains::file::{DocumentPage, FileRepository, Reading, StoredFile, document_text};
use crate::domains::provider::Connections;
use crate::domains::retrieval::page_pieces;
use crate::ports::llm_gateway::{
    LlmEvent, LlmGateway, LlmMessage, LlmPart, LlmRequest, ModelTarget,
};
use crate::shared::constants::{DOCUMENT_MAX_PAGES, SCAN_BLANK, SCAN_OUTPUT_TOKENS, SCAN_PROMPT};
use crate::shared::errors::{DomainError, DomainResult};
use crate::shared::ids::UserId;
use crate::shared::slot::Slot;
use crate::shared::tags::Tags;

const PROMPT_MAX_CHARS: usize = 4_000;
/// A request every model takes, which tells a refused page from a service in trouble.
const PROBE: &str = "Hello";
/// What counts as a loop: up to this many bytes, this many times, over at least this many bytes. A
/// page's own column of zeros or dotted line stays below it.
const REPEATED_MAX_BYTES: usize = 200;
const REPEATED_TIMES: usize = 30;
const REPEATED_MIN_BYTES: usize = 400;

/// `[scans]` as the operator wrote it.
#[derive(Clone, Debug, PartialEq)]
pub struct NewScans {
    /// `<connection key>/<model id>`.
    pub model: String,
    /// What the model is told with each page; [`SCAN_PROMPT`] without one.
    pub prompt: Option<String>,
    /// A document with more scanned pages waits until its user asks for them.
    pub max_pages: u32,
    /// US dollars per page, about.
    pub page_price: f64,
}

/// The one model that reads scans.
#[derive(Clone, Debug)]
pub struct ScanModel {
    prompt: String,
    max_pages: u32,
    page_price: f64,
    service: String,
    target: ModelTarget,
}

impl ScanModel {
    pub fn define(input: NewScans, connections: &Connections) -> DomainResult<Self> {
        let invalid = |message: &str| Err(DomainError::validation(message));
        let Some((provider, model)) = connections.named(&input.model) else {
            return invalid(
                "model must be <connection>/<model id>, with a connection of this file.",
            );
        };
        let prompt = input.prompt.unwrap_or_else(|| SCAN_PROMPT.to_owned());
        if prompt.trim().is_empty() || prompt.chars().count() > PROMPT_MAX_CHARS {
            return invalid("prompt must have 1 to 4000 characters.");
        }
        if input.max_pages as usize > DOCUMENT_MAX_PAGES {
            return Err(DomainError::validation(format!(
                "max_pages must be from 0 to {DOCUMENT_MAX_PAGES}."
            )));
        }
        if !input.page_price.is_finite() || input.page_price < 0.0 {
            return invalid("page_price must be US dollars per page, zero or more.");
        }
        Ok(Self {
            prompt,
            max_pages: input.max_pages,
            page_price: input.page_price,
            service: provider.name().to_owned(),
            target: ModelTarget {
                provider: provider.target(),
                remote_id: model.to_owned(),
                dialect: provider.dialect(),
                tags: Tags::default(),
            },
        })
    }
}

/// The scanned pages of one document that are left to read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScanWork {
    pub pages: u32,
    /// Nothing is sent until its user asks for it.
    pub waits: bool,
    /// US dollars, about; `None` when the operator named no price.
    pub cost: Option<f64>,
}

/// The model, if there is one, with the pages it reads.
pub struct Scans {
    model: Slot<ScanModel>,
    store: Arc<dyn ScanRepository>,
    files: Arc<dyn FileRepository>,
    reader: Arc<dyn DocumentReader>,
    gateway: Arc<dyn LlmGateway>,
}

impl Scans {
    pub fn new(
        model: Option<ScanModel>,
        store: Arc<dyn ScanRepository>,
        files: Arc<dyn FileRepository>,
        reader: Arc<dyn DocumentReader>,
        gateway: Arc<dyn LlmGateway>,
    ) -> Self {
        Self {
            model: Slot::new(model),
            store,
            files,
            reader,
            gateway,
        }
    }

    /// The name of the connection that receives the pictures.
    pub fn service(&self) -> Option<String> {
        self.model.get().map(|model| model.service.clone())
    }

    /// Uses another model from now on, or none.
    pub fn set_model(&self, model: Option<ScanModel>) {
        self.model.set(model);
    }

    /// Whether `model` answers, before it is used.
    pub async fn check(&self, model: &ScanModel) -> DomainResult<()> {
        let probe = vec![LlmPart::Text(PROBE.to_owned())];
        self.ask(model, probe).await.map(drop)
    }

    /// What is left of `file`; `None` when nothing is, or no model reads it.
    pub fn work(&self, file: &StoredFile) -> Option<ScanWork> {
        let model = self.model.get()?;
        let Some(Reading::Ready {
            unscanned_pages: pages @ 1..,
            scan_requested,
            ..
        }) = file.reading()
        else {
            return None;
        };
        let price = model.page_price;
        Some(ScanWork {
            pages,
            waits: !scan_requested && pages > model.max_pages,
            cost: (price > 0.0).then(|| f64::from(pages) * price),
        })
    }

    pub(crate) async fn request(&self, file: &StoredFile) -> DomainResult<()> {
        if self.model.get().is_none() {
            return Err(DomainError::validation(
                "No model is set up that reads scanned pages.",
            ));
        }
        self.store.request_scan(file).await
    }

    /// Reads one page for the next user after `last`, and gives that user; `None` when nothing is
    /// left. Every page is stored, so a restart goes on where it stopped.
    pub(crate) async fn next(&self, last: Option<UserId>) -> DomainResult<Option<UserId>> {
        if let Some((file, page, text)) = self.store.known_scan(last).await? {
            self.finish(&file, page, &text).await?;
            return Ok(Some(file.user_id()));
        }
        let Some(model) = self.model.get() else {
            return Ok(None);
        };
        let next = self.store.unscanned(last, model.max_pages).await?;
        let Some((file, page)) = next else {
            return Ok(None);
        };
        let user = file.user_id();
        // Without content it was deleted meanwhile.
        if let Some(bytes) = self.files.content(user, file.id()).await? {
            let text = self.read(&model, &file, bytes, page).await?;
            self.finish(&file, page, &text).await?;
        }
        Ok(Some(user))
    }

    async fn finish(&self, file: &StoredFile, page: u32, text: &str) -> DomainResult<()> {
        let page = DocumentPage {
            page,
            text: text.replace('\0', "").trim().to_owned(),
            scanned: true,
        };
        let pieces = page_pieces(std::slice::from_ref(&page));
        let mut pages = self.files.pages(file.user_id(), file.id()).await?;
        if !page.text.is_empty() {
            pages.push(page.clone());
        }
        let media = file.media();
        let size = media.map_or(0, |media| document_text(media, &pages).len() as u64);
        self.store.finish_scan(file, &page, &pieces, size).await?;
        tracing::info!(
            file_id = %file.id(),
            page = page.page,
            characters = page.text.chars().count(),
            "core.scans.read"
        );
        Ok(())
    }

    /// The text of a page, empty when it has none or cannot be read. An `Err` is the service's
    /// trouble, not the page's.
    async fn read(
        &self,
        model: &ScanModel,
        file: &StoredFile,
        bytes: Bytes,
        page: u32,
    ) -> DomainResult<String> {
        let Some(picture) = self.reader.picture(bytes, page).await? else {
            tracing::warn!(file_id = %file.id(), page, "core.scans.no_picture");
            return Ok(String::new());
        };
        let parts = vec![
            LlmPart::Text(model.prompt.clone()),
            LlmPart::Image {
                media_type: "image/png".to_owned(),
                data: picture,
            },
        ];
        match self.ask(model, parts).await {
            Ok(text) => Ok(page_text(&text).to_owned()),
            Err(error) => {
                // Tried again and again, one refused page would hold up every user's.
                let probe = self.ask(model, vec![LlmPart::Text(PROBE.to_owned())]);
                if probe.await.is_err() {
                    return Err(error);
                }
                tracing::warn!(file_id = %file.id(), page, error = %error, "core.scans.refused");
                Ok(String::new())
            }
        }
    }

    async fn ask(&self, model: &ScanModel, parts: Vec<LlmPart>) -> DomainResult<String> {
        let request = LlmRequest {
            model: model.target.remote_id.clone(),
            system: String::new(),
            messages: vec![LlmMessage {
                role: Role::User,
                parts,
                replay: None,
            }],
            tools: Vec::new(),
            max_output_tokens: SCAN_OUTPUT_TOKENS,
            reasoning: None,
            can_reason: false,
            audio_out: None,
            image_out: None,
            cache_breakpoints: false,
        };
        let failed = |message: &str| DomainError::upstream(message, "PROVIDER_ERROR");
        let mut stream = self.gateway.stream(&model.target, request).await?;
        let mut text = String::new();
        while let Some(event) = stream.next().await {
            match event? {
                LlmEvent::TextDelta { text: more, .. } => {
                    text.push_str(&more);
                    if let Some(end) = repeats_from(&text) {
                        tracing::warn!(model = %model.target.remote_id, "core.scans.repeats");
                        text.truncate(end);
                        return Ok(text);
                    }
                }
                LlmEvent::Finished { reason, .. } => {
                    return match reason {
                        FinishReason::Refusal | FinishReason::Error => {
                            Err(failed("The model did not read the page."))
                        }
                        _ => Ok(text),
                    };
                }
                _ => {}
            }
        }
        Err(failed("The model's answer ended early."))
    }
}

/// The page's text in an answer, without the code fence some models put around it.
fn page_text(answer: &str) -> &str {
    let answer = answer.trim();
    let text = answer
        .strip_prefix("```")
        .and_then(|rest| rest.strip_suffix("```"))
        .and_then(|rest| rest.split_once('\n'))
        .map_or(answer, |(_language, text)| text.trim());
    if text.trim_end_matches('.') == SCAN_BLANK {
        return "";
    }
    text
}

/// Where to cut a text that ends in the same words again and again, after the first of them. A
/// small model can end up in such a loop, which would last until its limit.
fn repeats_from(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    (1..=REPEATED_MAX_BYTES).find_map(|length| {
        let least = (length * REPEATED_TIMES).max(REPEATED_MIN_BYTES);
        let same = |&at: &usize| bytes[at] == bytes[at + length];
        let start = bytes.len().checked_sub(least)?;
        let last = bytes.len() - length;
        if !(start..last).all(|at| same(&at)) {
            return None;
        }
        let before = (0..start).rev().take_while(same).count();
        let end = start - before + length;
        (end..=bytes.len()).find(|end| text.is_char_boundary(*end))
    })
}

#[cfg(test)]
mod tests;
