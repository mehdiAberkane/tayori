//! Règles de planification de l'actualisation automatique, sans horloge ni
//! réseau : tout prend `now` en paramètre.

use crate::db::{PurgeLimits, ScheduleState};

/// Bornes de l'intervalle d'actualisation, en minutes.
pub const MIN_INTERVAL_MINUTES: u32 = 5;
pub const MAX_INTERVAL_MINUTES: u32 = 7 * 24 * 60;
/// Le recul après des erreurs ne dépasse pas une journée (ou l'intervalle
/// normal de la source s'il est plus long).
pub const MAX_BACKOFF_SECS: i64 = 24 * 3600;
/// Une source est signalée après autant d'échecs d'affilée.
pub const FLAG_AFTER_FAILURES: u32 = 3;
/// Trace des articles nettoyés gardée un an.
pub const FORGET_PURGED_AFTER_SECS: i64 = 365 * 86_400;

/// Temps entre deux nettoyages de la base.
pub const PURGE_EVERY_SECS: i64 = 3600;
/// Âge maximal d'un article non lu, en jours (ou la durée de conservation des
/// articles lus si elle est plus longue).
pub const KEEP_UNREAD_DAYS: u32 = 180;

const DAY_SECS: i64 = 86_400;

/// Intervalle effectif d'une source, en secondes, borné. Une page
/// suivie ou une base de vulnérabilités a un minimum plus long qu'un flux.
pub fn interval_secs(state: &ScheduleState, default_minutes: u32) -> i64 {
    let min = state.min_interval_minutes.max(MIN_INTERVAL_MINUTES);
    let minutes = state
        .interval_minutes
        .unwrap_or(default_minutes)
        .clamp(min, MAX_INTERVAL_MINUTES);
    i64::from(minutes) * 60
}

/// Délai avant le prochain passage : l'intervalle, doublé à chaque échec
/// d'affilée, sans dépasser `MAX_BACKOFF_SECS` (ou l'intervalle s'il est plus long).
pub fn delay_secs(interval: i64, failures: u32) -> i64 {
    if failures == 0 {
        return interval;
    }
    let factor = 1_i64 << failures.min(16);
    interval
        .saturating_mul(factor)
        .min(MAX_BACKOFF_SECS.max(interval))
}

/// Prochaine échéance d'une source (secondes Unix). Une source jamais lue est
/// due tout de suite ; un `Retry-After` du site est toujours respecté.
pub fn next_due(state: &ScheduleState, default_minutes: u32) -> i64 {
    let due = match state.last_fetched_at {
        None => i64::MIN,
        Some(last) => last.saturating_add(delay_secs(
            interval_secs(state, default_minutes),
            state.consecutive_failures,
        )),
    };
    due.max(state.retry_after_until.unwrap_or(i64::MIN))
}

/// Sources à actualiser maintenant : celles qui sont dues. Avec `force`
/// (« Actualiser » de la zone de notification), toutes les sources en bonne
/// santé le sont ; celles en erreur gardent leur recul, et un `Retry-After`
/// est toujours respecté. Au lancement, seules les sources dues partent
/// (TAY-61) : relancer Tayori ne refait pas toutes les demandes.
pub fn due_sources(
    states: &[ScheduleState],
    now: i64,
    default_minutes: u32,
    force: bool,
) -> Vec<i64> {
    states
        .iter()
        .filter(|s| {
            let waiting = s.retry_after_until.is_some_and(|until| until > now);
            if force && s.consecutive_failures == 0 {
                !waiting
            } else {
                next_due(s, default_minutes) <= now
            }
        })
        .map(|s| s.source_id)
        .collect()
}

/// Date avant laquelle les articles sont supprimés ; `None` si on les
/// garde pour toujours (`keep_days == 0`).
pub fn purge_before(now: i64, keep_days: u32) -> Option<i64> {
    (keep_days > 0).then(|| now.saturating_sub(i64::from(keep_days) * DAY_SECS))
}

/// Limites du nettoyage selon la durée de conservation des articles lus. Un
/// non lu n'est jamais supprimé plus tôt qu'un lu : « Toujours » vaut pour les deux.
pub fn purge_limits(now: i64, keep_read_days: u32) -> PurgeLimits {
    let keep_unread_days = match keep_read_days {
        0 => 0,
        days => days.max(KEEP_UNREAD_DAYS),
    };
    PurgeLimits {
        read_before: purge_before(now, keep_read_days),
        unread_before: purge_before(now, keep_unread_days),
        forget_before: now.saturating_sub(FORGET_PURGED_AFTER_SECS),
    }
}

/// Une source est signalée après plusieurs échecs d'affilée.
pub fn is_flagged(consecutive_failures: u32) -> bool {
    consecutive_failures >= FLAG_AFTER_FAILURES
}
