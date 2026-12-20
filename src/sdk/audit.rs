//! The trail of staff actions (ADR 0132 §Audit): every role change and every entry a resource adds is logged as
//! `[AUDIT]` and raised as `audit` in every resource, in order with the events of the step.

use tracing::{field, info};

use crate::event::{AuditEntry, AuditIssuer, AuditTarget, GameEvent};
use crate::roles::{MAX_AUDIT_DATA, MAX_REASON, RoleError, account_key_ok, right_name_ok};

use super::{Issuer, RoleTarget, ServerApi};

/// Whether `reason` fits an audit entry or a role change: printable text of up to `MAX_REASON` bytes.
pub(super) fn reason_ok(reason: &str) -> bool {
    reason.len() <= MAX_REASON && !reason.chars().any(char::is_control)
}

impl ServerApi<'_> {
    /// Adds the entry `"<resource>:<action>"` of resource `resource` to the trail, in the name of `issuer`, or of the
    /// resource itself without one. `action` is named `[a-z0-9_]`, 1..32 bytes; `reason` is printable text of up to
    /// `MAX_REASON` bytes, empty for none; `data` is JSON of up to `MAX_AUDIT_DATA` bytes. Fails when the issuer is a
    /// player who left or the target is a player who is not connected.
    pub fn audit_resource(
        &mut self,
        resource: &str,
        action: &str,
        issuer: Option<&Issuer>,
        target: Option<&RoleTarget>,
        reason: &str,
        data: Option<String>,
    ) -> Result<(), RoleError> {
        if !right_name_ok(action) {
            return Err(RoleError::InvalidAction(action.to_string()));
        }
        if !reason_ok(reason) {
            return Err(RoleError::InvalidReason);
        }
        if data.as_ref().is_some_and(|d| d.len() > MAX_AUDIT_DATA) {
            return Err(RoleError::DataTooLarge);
        }
        let issuer = match issuer {
            Some(issuer) if !self.issuer_present(issuer) => return Err(RoleError::IssuerExpired),
            Some(issuer) => self.audit_issuer(issuer),
            None => AuditIssuer {
                kind: "resource",
                name: resource.to_string(),
                account: None,
                player: None,
            },
        };
        let target = match target {
            None => None,
            Some(RoleTarget::Player(id)) => {
                let (account, _) = self
                    .roster
                    .account_session(id.0)
                    .ok_or(RoleError::PlayerNotFound(id.0))?;
                Some(AuditTarget {
                    account: account.map(str::to_string),
                    name: self.player_name(*id),
                    player: Some(*id),
                })
            }
            Some(RoleTarget::Account(key)) if account_key_ok(key) => Some(AuditTarget {
                account: Some(key.clone()),
                name: None,
                player: None,
            }),
            Some(RoleTarget::Account(_)) => return Err(RoleError::InvalidAccount),
        };
        self.audit(AuditEntry {
            time: self.roster.unix_now(),
            action: format!("{resource}:{action}"),
            issuer,
            target,
            reason: reason.to_string(),
            role: None,
            data,
        });
        Ok(())
    }

    /// Who `issuer` is, as an audit entry names them.
    pub(super) fn audit_issuer(&self, issuer: &Issuer) -> AuditIssuer {
        AuditIssuer {
            kind: issuer.kind(),
            name: self.issuer_name(issuer),
            account: self.issuer_account(issuer),
            player: match issuer {
                Issuer::Player { id, .. } => Some(*id),
                Issuer::Console | Issuer::Operator { .. } => None,
            },
        }
    }

    /// The name of connected player `id`.
    pub(super) fn player_name(&self, id: super::PlayerId) -> Option<String> {
        self.roster.player_summary(id.0).map(|p| crate::text::name_str(&p.name))
    }

    /// Logs `entry` as `[AUDIT]` and raises `audit` with it.
    pub(super) fn audit(&mut self, entry: AuditEntry) {
        let issuer = if entry.issuer.name == entry.issuer.kind {
            entry.issuer.kind.to_string()
        } else {
            format!("{} {}", entry.issuer.kind, entry.issuer.name)
        };
        let target = entry.target.as_ref();
        let role = entry.role.as_ref();
        let ends_at = role.map(|r| r.ends_at.map_or_else(|| "never".to_string(), |end| end.to_string()));
        // Quoted and escaped, so nothing in a name, a reason or the data reads as another field or another line.
        info!(
            action = ?entry.action,
            issuer = ?issuer,
            issuer_account = entry.issuer.account.as_ref().map(field::debug),
            issuer_id = entry.issuer.player.map(|p| p.0),
            target_account = target.and_then(|t| t.account.as_ref()).map(field::debug),
            target_name = target.and_then(|t| t.name.as_ref()).map(field::debug),
            target_id = target.and_then(|t| t.player).map(|p| p.0),
            role = role.map(|r| field::debug(&r.role)),
            ends_at = ends_at.as_ref().map(field::display),
            before = role.map(|r| field::debug(r.before.join(","))),
            after = role.map(|r| field::debug(r.after.join(","))),
            reason = (!entry.reason.is_empty()).then(|| field::debug(&entry.reason)),
            data = entry.data.as_ref().map(field::debug),
            "[AUDIT] {}",
            if role.is_some() { "role" } else { "resource" }
        );
        self.roster.push_event(GameEvent::Audit(Box::new(entry)));
    }
}
