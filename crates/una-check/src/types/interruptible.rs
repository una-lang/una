//! The interruptible operations: the waits that a deadline may cut (ADR 0116 rule 12, amendment
//! of 2026-12-09, #2866; `spec/26 §7` rule 3).
//!
//! The list is closed. Membership is by the resolved declaration (module, capability,
//! operation), never by name: a capability of the package called `Limit` or `HttpServer` is not
//! on it. An operation on it counts as interruptible at every site that can perform it, whatever
//! handler serves it (item 2 of the amendment). Each entry carries its time-out failure and the
//! failure label the operation declares (`spec/07 §7` rule 4), which is the bound of IF8 (item 3):
//! never the operation's `accepts` label, and never raised by a label that a binding's header
//! gives the operation (S-18).
//!
//! The driver's wait for a tick is on the amendment's list too, but only a host stop cuts it, so
//! no deadline check reads it and it has no entry here.
//!
//! The test `tests/interruptible.rs` ties every read of the covering deadline in the two
//! engines to an entry of this table, so an engine cannot cut a wait that the checker does not
//! count (Owner decision 72, Q6).

use una_core::Label;
use una_syntax::ast::Level;

use super::env::Env;
use super::ty::CapId;

/// The module that declares an interruptible operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    /// The prelude, whose host declarations `std.host` names (`spec/10 §11` rule 10).
    Host,
    /// `std.limit` (`spec/27 §10`).
    Limit,
}

/// One entry of the closed list of the interruptible operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interruptible {
    /// The module that declares the capability.
    pub home: Home,
    /// The capability's name in that module.
    pub capability: &'static str,
    /// The operation, `None` for every operation of the capability.
    pub operation: Option<&'static str>,
    /// The failure a deadline gives it, `Kind.Variant`.
    pub failure: &'static str,
    /// The failure label it declares: the bound of IF8.
    pub level: Level,
    /// Whether the check also applies at a `first of` whose losing branch can cancel it while
    /// it waits (Owner decision 73, #2866). `acquire`: a branch can reach it with no effect in
    /// its effect set, through a `limiter` it installs itself, so the race's timing floor (ADR
    /// 0117 IF3) does not see it. Not `next`: no branch of `first of` can reach an operation of
    /// `HttpServer` (U3033, `spec/31 §1` rule 4). Not `Http`: ADR 0117 IF3 keeps a loser's
    /// request ending `interrupted`, with no failure to label, and its sinks under the floor.
    pub race: bool,
}

/// The closed list (ADR 0116 rule 12, amendment of 2026-12-09, item 1).
pub const INTERRUPTIBLE: [Interruptible; 3] = [
    // `spec/24 §5`, S-15: every argument of `Http` decides its failure, capped at `internal`.
    Interruptible {
        home: Home::Host,
        capability: "Http",
        operation: None,
        failure: "HttpError.TimedOut",
        level: Level::Internal,
        race: false,
    },
    // `spec/27 §10` rule 4: `Limited` is `internal`.
    Interruptible {
        home: Home::Limit,
        capability: "Limit",
        operation: Some("acquire"),
        failure: "Limited.RateLimited",
        level: Level::Internal,
        race: true,
    },
    // `spec/31 §1` rule 5 item 1: the outcome of `next` is `public`.
    Interruptible {
        home: Home::Host,
        capability: "HttpServer",
        operation: Some("next"),
        failure: "ServeError.TimedOut",
        level: Level::Public,
        race: false,
    },
];

/// An operation that a site can reach and that a deadline may cut, as a message names it.
#[derive(Clone, Debug)]
pub(crate) struct Cut {
    /// `Http.get`, `Limit.acquire`, `HttpServer.next`.
    pub(crate) name: String,
    /// The variant of its time-out failure, `TimedOut` or `RateLimited`.
    pub(crate) failure: &'static str,
    /// The failure label it declares.
    pub(crate) bound: Label,
    /// Whether the check applies at a `first of` ([`Interruptible::race`]).
    pub(crate) race: bool,
}

impl Interruptible {
    /// Its failure label as a label.
    pub(crate) fn bound(&self) -> Label {
        Label {
            level: self.level,
            ..Label::public()
        }
    }

    /// The variant of its time-out failure.
    pub(crate) fn variant(&self) -> &'static str {
        self.failure
            .split_once('.')
            .map_or(self.failure, |(_, variant)| variant)
    }
}

/// The entry of `op` of the capability `cap` when it is on the list, by its declaration: the
/// capability's module is the prelude, or `std.limit` as the module of its `limiter`, and its
/// name and the operation's match. O(1): a table of three entries.
pub(crate) fn interruptible(env: &Env<'_>, cap: CapId, op: &str) -> Option<Cut> {
    let capability = env.capabilities.get(cap)?;
    // `std.limit` is loaded only for a package that imports it; its module is that of the
    // handler `limiter` it declares.
    let limit = env
        .limiter
        .and_then(|id| env.handlers.get(id))
        .map(|limiter| limiter.module);
    let entry = INTERRUPTIBLE.iter().find(|entry| {
        let home = match entry.home {
            Home::Host => capability.module == env.prelude,
            Home::Limit => limit == Some(capability.module),
        };
        home && entry.capability == capability.name && entry.operation.is_none_or(|o| o == op)
    })?;
    // The operation must be one the capability declares.
    capability.ops.iter().find(|def| def.name == op)?;
    Some(Cut {
        name: format!("{}.{op}", entry.capability),
        failure: entry.variant(),
        bound: entry.bound(),
        race: entry.race,
    })
}
