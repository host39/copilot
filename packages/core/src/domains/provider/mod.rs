//! `provider`: connections to model providers and their models (capability defaults, locks,
//! dialects, and model sync rules).

mod capabilities;
mod deployments;
mod entities;
mod headers;
mod model_service;
mod ports;
mod price;
mod service;
mod values;

pub use crate::domains::provider::capabilities::{
    Capabilities, Capability, CapabilityOverrides, Lock, Locks, reasoning_off_with_tools,
};
pub use crate::domains::provider::deployments::DeploymentService;
pub use crate::domains::provider::entities::{
    Connections, Model, ModelParts, ModelRule, NewProvider, Provider,
};
pub use crate::domains::provider::headers::ProviderHeaders;
pub use crate::domains::provider::model_service::{ModelService, ModelView};
pub use crate::domains::provider::ports::{
    DeploymentRepository, ModelRepository, OfferedModel, ProviderRepository,
};
pub use crate::domains::provider::price::Price;
pub use crate::domains::provider::service::{ProviderDetails, ProviderService, ProviderStatus};
pub use crate::domains::provider::values::{
    ANTHROPIC_VERSION, Dialect, OpenAiApi, Preset, ProviderKind,
};
