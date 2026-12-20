//! Roles and rights (ADR 0132): the authority of players and issuers, what resources read of roles, and the one function
//! that changes them, with its delegation check, its write and its audit entry.

use tracing::warn;

use crate::event::{AuditEntry, AuditIssuer, AuditRole, AuditTarget, GameEvent, PlayerRoleChange, RoleChangeReason};
use crate::ids::PlayerId;
use crate::roles::{Assignment, Authority, Role, RoleError, account_key_ok};

use super::audit::reason_ok;
use super::{ApiError, ServerApi};

/// The person behind a request (ADR 0132 §Issuers). The rights, grants and rank it acts with are read at every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issuer {
    /// The local console on the server's standard input: every right and role, and it outranks everybody.
    Console,
    /// An operator of the configuration, acting with its roles.
    Operator { name: String, roles: Vec<String> },
    /// A connected player, while it is the connection with `token`.
    Player { id: PlayerId, token: u32 },
}

impl Issuer {
    /// `"console"`, `"operator"` or `"player"`.
    pub fn kind(&self) -> &'static str {
        match self {
            Issuer::Console => "console",
            Issuer::Operator { .. } => "operator",
            Issuer::Player { .. } => "player",
        }
    }
}

/// Whom a role read or change is about: a connected player or an account that may be offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleTarget {
    Player(PlayerId),
    Account(String),
}

/// A change of one role of an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleChange {
    /// Gives the role for `seconds`, for good with None; giving a held role again replaces its end.
    Add {
        seconds: Option<u64>,
    },
    Remove,
}

impl ServerApi<'_> {
    /// The roles of the configuration, with what `includes` adds.
    pub fn role_definitions(&self) -> Vec<Role> {
        self.roles.set.iter().cloned().collect()
    }

    /// The rights of resource `resource` that a role lists.
    pub fn role_resource_rights(&self, resource: &str) -> Vec<String> {
        self.roles
            .set
            .resource_rights(resource)
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// Who holds which role, of `account` only when given, offline accounts included.
    pub fn role_assignments(&self, account: Option<&str>) -> Vec<Assignment> {
        self.roles
            .store
            .assignments()
            .iter()
            .filter(|a| account.is_none_or(|k| a.account == k))
            .cloned()
            .collect()
    }

    /// The auth resource whose accounts hold roles; None when no auth resource names accounts.
    pub fn role_auth_resource(&self) -> Option<&str> {
        self.roles.store.auth_resource()
    }

    /// The account of player `id`, None for a guest; Err without the player.
    pub fn player_account(&self, id: PlayerId) -> Result<Option<String>, ApiError> {
        let (account, _) = self.roster.account_session(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        Ok(account.map(str::to_string))
    }

    /// The roles the account of player `id` holds, ranked first; none for a guest.
    pub fn player_roles(&self, id: PlayerId) -> Result<Vec<String>, ApiError> {
        let (account, _) = self.roster.account_session(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        Ok(account.map(|a| self.held_roles(a)).unwrap_or_default())
    }

    /// What player `id` acts with: the roles that act in its session.
    pub fn player_authority(&self, id: PlayerId) -> Result<Authority, ApiError> {
        let (account, confirmed) = self.roster.account_session(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        Ok(account
            .map(|a| self.account_authority(a, confirmed))
            .unwrap_or_default())
    }

    /// The issuer of a request that player `id` makes now; None when no player has the id.
    pub fn player_issuer(&self, id: PlayerId) -> Option<Issuer> {
        self.roster.player_token(id.0).map(|token| Issuer::Player { id, token })
    }

    /// Whether `issuer` is still there: false for a player who left, even when a new player has the id.
    pub fn issuer_present(&self, issuer: &Issuer) -> bool {
        match issuer {
            Issuer::Console | Issuer::Operator { .. } => true,
            Issuer::Player { id, token } => self.player_is(*id, *token),
        }
    }

    /// The roles `issuer` may hand out and take away now: those in its grants, and of them a role with a rank only when
    /// the issuer's rank is higher. Empty without an auth resource; Err when the issuer is a player who left.
    pub fn grantable_roles(&self, issuer: &Issuer) -> Result<Vec<String>, RoleError> {
        let authority = self.issuer_authority(issuer)?;
        if self.roles.store.auth_resource().is_none() {
            return Ok(Vec::new());
        }
        Ok(self
            .roles
            .set
            .iter()
            .filter(|r| authority.grants(&r.name) && r.rank.is_none_or(|rank| authority.outranks(rank)))
            .map(|r| r.name.clone())
            .collect())
    }

    /// What `issuer` acts with now; Err when the issuer is a player who left.
    pub fn issuer_authority(&self, issuer: &Issuer) -> Result<Authority, RoleError> {
        match issuer {
            Issuer::Console => Ok(Authority::console()),
            Issuer::Operator { roles, .. } => Ok(self.roles.set.authority(roles.iter().map(String::as_str))),
            Issuer::Player { id, token } => {
                if !self.player_is(*id, *token) {
                    return Err(RoleError::IssuerExpired);
                }
                self.player_authority(*id).map_err(|_| RoleError::IssuerExpired)
            }
        }
    }

    /// The display name of `issuer`: `console`, the operator's name, or the player's name; empty for a player who left.
    pub fn issuer_name(&self, issuer: &Issuer) -> String {
        match issuer {
            Issuer::Console => "console".to_string(),
            Issuer::Operator { name, .. } => name.clone(),
            Issuer::Player { id, token } if self.player_is(*id, *token) => self.player_name(*id).unwrap_or_default(),
            Issuer::Player { .. } => String::new(),
        }
    }

    /// The account of `issuer`, which only a player has.
    pub fn issuer_account(&self, issuer: &Issuer) -> Option<String> {
        match issuer {
            Issuer::Player { id, token } if self.player_is(*id, *token) => self.player_account(*id).ok().flatten(),
            _ => None,
        }
    }

    /// The rank of the account `target` names, from every role it holds, whether or not it acts in a session: what
    /// protects the account.
    pub fn target_rank(&self, target: &RoleTarget) -> Result<u8, RoleError> {
        match self.target_account(target) {
            Ok(account) => Ok(self
                .roles
                .set
                .rank(self.roles.store.of(&account).map(|a| a.role.as_str()))),
            Err(RoleError::Guest(_)) => Ok(0),
            Err(e) => Err(e),
        }
    }

    /// Confirms the session of the waiting connection `id` with `token`: its roles with `confirm` act from its accept on.
    pub fn confirm_pending_roles(&mut self, id: PlayerId, token: u32) -> Result<(), ApiError> {
        if self.roster.confirm_pending(id.0, token) {
            Ok(())
        } else {
            Err(ApiError::PendingNotFound(id))
        }
    }

    /// Confirms the session of player `id`: each role with `confirm` its account holds starts to act, with
    /// `player_role_change` and `"confirmed"`. A confirmed session changes nothing.
    pub fn confirm_player_roles(&mut self, id: PlayerId) -> Result<(), ApiError> {
        let confirmed = self.roster.confirm_session(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        if confirmed {
            return Ok(());
        }
        let Ok(Some(account)) = self.player_account(id) else {
            return Ok(());
        };
        let waiting: Vec<String> = self
            .roles
            .store
            .of(&account)
            .filter(|a| self.roles.set.get(&a.role).is_some_and(|r| r.confirm))
            .map(|a| a.role.clone())
            .collect();
        for role in waiting {
            self.roster.push_event(GameEvent::RoleChange(PlayerRoleChange {
                player: id,
                role,
                held: true,
                reason: RoleChangeReason::Confirmed,
            }));
        }
        Ok(())
    }

    /// Gives or takes away `role` of the account `target` names, in the name of `issuer`, with `reason` (up to
    /// `MAX_REASON` printable bytes). The role must be in the issuer's grants and the issuer must outrank the account,
    /// and a role with a rank needs a higher rank; giving one replaces the role with a rank the account held, which the
    /// issuer must be allowed to take away too. Nobody changes their own roles. The change is written before it applies:
    /// on a write failure nothing changes and nothing is announced.
    pub fn change_role(
        &mut self,
        issuer: &Issuer,
        target: &RoleTarget,
        role: &str,
        change: RoleChange,
        reason: &str,
    ) -> Result<(), RoleError> {
        let authority = self.issuer_authority(issuer)?;
        // First, so that an issuer who may not hand the role out learns nothing of roles, accounts or players.
        if !authority.grants(role) {
            return Err(RoleError::NotGranted(role.to_string()));
        }
        if self.roles.store.auth_resource().is_none() {
            return Err(RoleError::NoAuthResource);
        }
        let ranked = |set: &crate::roles::RoleSet, name: &str| set.get(name).and_then(|r| r.rank);
        let def_rank = match self.roles.set.get(role) {
            Some(def) => def.rank,
            None => return Err(RoleError::UnknownRole(role.to_string())),
        };
        if !reason_ok(reason) {
            return Err(RoleError::InvalidReason);
        }
        let account = self.target_account(target)?;
        if self.issuer_account(issuer).as_deref() == Some(account.as_str()) {
            return Err(RoleError::OwnRoles);
        }
        let may_change = |name: &str| -> Result<(), RoleError> {
            if !authority.grants(name) {
                return Err(RoleError::NotGranted(name.to_string()));
            }
            if let Some(rank) = ranked(&self.roles.set, name)
                && !authority.outranks(rank)
            {
                return Err(RoleError::RankTooLow(name.to_string()));
            }
            Ok(())
        };
        if !authority.outranks(self.target_rank(&RoleTarget::Account(account.clone()))?) {
            return Err(RoleError::NotOutranked);
        }
        may_change(role)?;
        let now = self.roster.unix_now();
        let before = self.held_roles(&account);
        let audit_issuer = self.audit_issuer(issuer);
        let mut next = self.roles.store.assignments().to_vec();
        let mut replaced = None;
        let ends_at = match change {
            RoleChange::Add { seconds } => {
                if def_rank.is_some()
                    && let Some(old) = next
                        .iter()
                        .find(|a| a.account == account && a.role != role && ranked(&self.roles.set, &a.role).is_some())
                {
                    may_change(&old.role)?;
                    replaced = Some(old.role.clone());
                }
                next.retain(|a| !(a.account == account && (a.role == role || Some(&a.role) == replaced.as_ref())));
                let until = seconds.map(|s| now.saturating_add(s));
                next.push(Assignment {
                    account: account.clone(),
                    role: role.to_string(),
                    ends_at: until,
                    given_by: self.issuer_by(issuer),
                    given_at: now,
                    reason: reason.to_string(),
                });
                if next.len() > crate::roles::MAX_ASSIGNMENTS {
                    return Err(RoleError::TooManyAssignments);
                }
                until
            }
            RoleChange::Remove => {
                let Some(at) = next.iter().position(|a| a.account == account && a.role == role) else {
                    return Err(RoleError::NotHeld(role.to_string()));
                };
                next.remove(at).ends_at
            }
        };
        self.roles
            .store
            .replace(next)
            .map_err(|e| RoleError::Write(e.to_string()))?;
        if let Some(old) = &replaced {
            self.announce(&account, old, RoleChangeReason::Revoked);
        }
        let (action, reason_kind) = match change {
            RoleChange::Add { .. } => ("role_add", RoleChangeReason::Granted),
            RoleChange::Remove => ("role_remove", RoleChangeReason::Revoked),
        };
        self.announce(&account, role, reason_kind);
        let (name, player) = match target {
            RoleTarget::Player(id) => (self.player_name(*id), Some(*id)),
            RoleTarget::Account(_) => (None, None),
        };
        let after = self.held_roles(&account);
        self.audit(AuditEntry {
            time: now,
            action: action.to_string(),
            issuer: audit_issuer,
            target: Some(AuditTarget {
                account: Some(account),
                name,
                player,
            }),
            reason: reason.to_string(),
            role: Some(AuditRole {
                role: role.to_string(),
                ends_at,
                before,
                after,
            }),
            data: None,
        });
        Ok(())
    }

    /// Takes away the roles whose time ran out, with `player_role_change` and `"expired"`, in the name of the server.
    pub(crate) fn expire_roles(&mut self) {
        let now = self.roster.unix_now();
        let (gone, error) = self.roles.store.expire(now);
        if let Some(e) = error {
            warn!(
                "the role list could not be written: {e}; the ended roles are taken away and stay in the file until the next start"
            );
        }
        for (i, a) in gone.iter().enumerate() {
            self.announce(&a.account, &a.role, RoleChangeReason::Expired);
            // The roles of the account that end later in this step are still held after this entry.
            let later = gone[i + 1..]
                .iter()
                .filter(|b| b.account == a.account)
                .map(|b| b.role.clone());
            let after = self.rank_order(self.held_roles(&a.account).into_iter().chain(later));
            let before = self.rank_order(after.iter().cloned().chain([a.role.clone()]));
            self.audit(AuditEntry {
                time: now,
                action: "role_expire".to_string(),
                issuer: AuditIssuer {
                    kind: "server",
                    name: "server".to_string(),
                    account: None,
                    player: None,
                },
                target: Some(AuditTarget {
                    account: Some(a.account.clone()),
                    name: None,
                    player: None,
                }),
                reason: String::new(),
                role: Some(AuditRole {
                    role: a.role.clone(),
                    ends_at: a.ends_at,
                    before,
                    after,
                }),
                data: None,
            });
        }
    }

    // `player_role_change` for every connected player of `account`.
    fn announce(&mut self, account: &str, role: &str, reason: RoleChangeReason) {
        let held = matches!(reason, RoleChangeReason::Granted | RoleChangeReason::Confirmed);
        for (player, _) in self.roster.account_players(account) {
            self.roster.push_event(GameEvent::RoleChange(PlayerRoleChange {
                player,
                role: role.to_string(),
                held,
                reason,
            }));
        }
    }

    // The roles `account` holds, the one with a rank first.
    fn held_roles(&self, account: &str) -> Vec<String> {
        self.rank_order(self.roles.store.of(account).map(|a| a.role.clone()))
    }

    // `roles` with the one with a rank first, then by name.
    fn rank_order(&self, roles: impl IntoIterator<Item = String>) -> Vec<String> {
        let mut roles: Vec<(u8, String)> = roles
            .into_iter()
            .map(|role| (self.roles.set.get(&role).and_then(|r| r.rank).unwrap_or(0), role))
            .collect();
        roles.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        roles.into_iter().map(|(_, role)| role).collect()
    }

    // What a session of `account` acts with: a role with `confirm` only once the session is confirmed.
    fn account_authority(&self, account: &str, confirmed: bool) -> Authority {
        let set = &self.roles.set;
        let acting = self
            .roles
            .store
            .of(account)
            .filter(|a| confirmed || set.get(&a.role).is_some_and(|r| !r.confirm))
            .map(|a| a.role.as_str());
        set.authority(acting)
    }

    // The account `target` names: a connected player's, or a valid key.
    fn target_account(&self, target: &RoleTarget) -> Result<String, RoleError> {
        match target {
            RoleTarget::Player(id) => match self.roster.account_session(id.0) {
                Some((Some(account), _)) => Ok(account.to_string()),
                Some((None, _)) => Err(RoleError::Guest(id.0)),
                None => Err(RoleError::PlayerNotFound(id.0)),
            },
            RoleTarget::Account(key) if account_key_ok(key) => Ok(key.clone()),
            RoleTarget::Account(_) => Err(RoleError::InvalidAccount),
        }
    }

    // How `roles.toml` names who gave a role.
    fn issuer_by(&self, issuer: &Issuer) -> String {
        match issuer {
            Issuer::Console => "console".to_string(),
            Issuer::Operator { name, .. } => format!("operator:{name}"),
            Issuer::Player { .. } => match self.issuer_account(issuer) {
                Some(account) => format!("account:{account}"),
                None => "player".to_string(),
            },
        }
    }

    // Whether player `id` is still the connection with `token`.
    fn player_is(&self, id: PlayerId, token: u32) -> bool {
        self.roster.player_token(id.0) == Some(token)
    }
}
