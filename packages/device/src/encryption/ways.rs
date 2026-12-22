//! The ways to unlock an account: slots of rsauth's vault.

use copilot_contracts::{NewKeyRequest, UnlockRequest, UnlockWay, UnlockWayKind};
use copilot_core::{DomainError, DomainResult};
use rsauth::base64url;
use rsauth::vault::{self, Header, Keys, OsRandom, RecoveryKey, Secret, Slot, SlotKind, new_id};

use crate::encryption::client::Vault;
use crate::encryption::refused;
use crate::encryption::sync::blocking;

/// A new key with its ways to unlock. The recovery key is always one of them.
pub async fn new_keys(input: NewKeyRequest) -> DomainResult<(Keys, Vec<Slot>)> {
    blocking(move || {
        let keys = Keys::generate(&mut OsRandom);
        let ways = [
            (UnlockWayKind::RecoveryKey, Some(input.recovery_key)),
            (UnlockWayKind::Password, input.export_key),
            (UnlockWayKind::Passphrase, input.passphrase),
        ];
        let mut slots = Vec::new();
        for (kind, secret) in ways {
            if let Some(secret) = secret {
                let id = new_id(&mut OsRandom);
                slots.push(make_slot(&keys, &id, kind, &secret)?);
            }
        }
        Ok((keys, slots))
    })
    .await
}

pub fn make_slot(keys: &Keys, id: &str, kind: UnlockWayKind, secret: &str) -> DomainResult<Slot> {
    let random = &mut OsRandom;
    let slot = match kind {
        UnlockWayKind::RecoveryKey => RecoveryKey::parse(secret)
            .and_then(|secret| keys.recovery(random, id, "Recovery Key", &secret)),
        UnlockWayKind::Password => {
            let secret = base64url::decode(secret).unwrap_or_default();
            keys.password(random, id, "Sign-In Password", &secret)
        }
        UnlockWayKind::Passphrase => keys.passphrase(random, id, "Passphrase", secret),
    };
    slot.map_err(|error| refused(&error))
}

pub fn unlock_with(
    header: &Header,
    seen: i64,
    input: &UnlockRequest,
) -> DomainResult<(Keys, String)> {
    let kind = slot_kind(input.kind);
    let slot = header.slots.iter().find(|slot| slot.kind == kind);
    let slot = slot.ok_or_else(|| {
        DomainError::business_rule(
            "The account cannot be unlocked this way.",
            "UNLOCK_WAY_MISSING",
        )
    })?;
    let open = |secret: &Secret<'_>| vault::unlock(header, &slot.id, secret, Some(seen));
    let keys = match input.kind {
        UnlockWayKind::RecoveryKey => {
            RecoveryKey::parse(&input.secret).and_then(|key| open(&Secret::RecoveryKey(&key)))
        }
        UnlockWayKind::Password => {
            let secret = base64url::decode(&input.secret).unwrap_or_default();
            open(&Secret::Password(&secret))
        }
        UnlockWayKind::Passphrase => open(&Secret::Passphrase(&input.secret)),
    };
    let keys = keys.map_err(|error| refused(&error))?;
    Ok((keys, slot.id.clone()))
}

pub fn slot_kind(kind: UnlockWayKind) -> SlotKind {
    match kind {
        UnlockWayKind::Password => SlotKind::Password,
        UnlockWayKind::Passphrase => SlotKind::Passphrase,
        UnlockWayKind::RecoveryKey => SlotKind::RecoveryKey,
    }
}

pub fn list(vault: &Vault) -> Vec<UnlockWay> {
    let ways = vault.header.slots.iter().filter_map(|slot| {
        let kind = match slot.kind {
            SlotKind::Password => UnlockWayKind::Password,
            SlotKind::Passphrase => UnlockWayKind::Passphrase,
            SlotKind::RecoveryKey => UnlockWayKind::RecoveryKey,
            // No app can use the others yet.
            _ => return None,
        };
        Some(UnlockWay {
            id: slot.id.clone(),
            kind,
            label: slot.label.clone(),
            stale: vault.stale.contains(&slot.id),
        })
    });
    ways.collect()
}
