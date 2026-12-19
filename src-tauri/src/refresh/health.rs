//! Santé des sources : rythme de publication et intervalle conseillé, sans
//! horloge ni réseau.

use serde::Serialize;

use super::schedule::interval_secs;
use crate::db::{Publications, ScheduleState};

const DAY_SECS: i64 = 86_400;
/// Période sur laquelle le rythme est mesuré.
const WINDOW_SECS: i64 = 28 * DAY_SECS;
/// Sur moins de jours, le rythme ne veut rien dire.
const MIN_SPAN_SECS: i64 = 3 * DAY_SECS;
/// Intervalles conseillés, en minutes : ceux que les réglages proposent.
const CHOICES: [u32; 6] = [15, 30, 60, 180, 360, 1440];
/// On ne conseille un autre intervalle que s'il change vraiment les choses.
const WORTH_RATIO: u32 = 4;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceHealth {
    pub source_id: i64,
    /// Date de l'article le plus récent jamais reçu.
    pub last_article_at: Option<i64>,
    /// Articles par semaine ; `None` s'il est trop tôt pour le dire.
    pub per_week: Option<f64>,
    /// Intervalle appliqué aujourd'hui, en minutes.
    pub interval_minutes: u32,
    /// Intervalle mieux adapté au rythme de la source, s'il y en a un.
    pub suggested_minutes: Option<u32>,
    /// Articles de la période et combien ont été lus un par un ; `None` tant
    /// que les lectures ne sont pas notées depuis assez longtemps.
    pub reading: Option<Reading>,
}

/// Ce qui a été lu d'une source sur la période mesurée (TAY-65).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub received: u32,
    pub read: u32,
}

/// Début de la période mesurée. Elle ne dépasse pas la durée de conservation des
/// articles lus : au-delà, il en manquerait.
pub fn window_start(now: i64, keep_read_days: u32) -> i64 {
    let kept = match keep_read_days {
        0 => WINDOW_SECS,
        days => i64::from(days) * DAY_SECS,
    };
    now - WINDOW_SECS.min(kept)
}

/// Durée sur laquelle les articles de la source sont tous connus.
fn known_span(p: &Publications, now: i64, window_start: i64) -> i64 {
    let first = p.oldest_at.map_or(p.created_at, |at| at.min(p.created_at));
    now - first.max(window_start)
}

/// Deux passages entre deux articles, en moyenne ; un par jour au moins.
fn fitting_minutes(recent: u32, span: i64) -> u32 {
    if recent == 0 {
        return 1440;
    }
    let target = span / 60 / i64::from(recent) / 2;
    CHOICES
        .into_iter()
        .rev()
        .find(|&m| i64::from(m) <= target)
        .unwrap_or(CHOICES[0])
}

/// État d'une source ; `window_start` est celui donné à `Database::publications`,
/// `read_stats_since` la date depuis laquelle les lectures sont notées.
pub fn assess(
    p: &Publications,
    state: &ScheduleState,
    default_minutes: u32,
    now: i64,
    (window_start, read_stats_since): (i64, i64),
) -> SourceHealth {
    let interval = u32::try_from(interval_secs(state, default_minutes) / 60).unwrap_or(u32::MAX);
    let span = known_span(p, now, window_start);
    let known = span >= MIN_SPAN_SECS;
    // Une source jamais lue, ou en panne, ne dit rien de son rythme.
    let healthy = state.last_fetched_at.is_some() && state.consecutive_failures == 0;
    let suggested = fitting_minutes(p.recent, span.max(1)).max(state.min_interval_minutes);
    let worth = suggested >= interval.saturating_mul(WORTH_RATIO)
        || interval >= suggested.saturating_mul(WORTH_RATIO);
    SourceHealth {
        source_id: p.source_id,
        last_article_at: p.last_article_at,
        per_week: known.then(|| f64::from(p.recent) * 7.0 * DAY_SECS as f64 / span as f64),
        interval_minutes: interval,
        suggested_minutes: (known && healthy && worth).then_some(suggested),
        // Toute la période doit être couverte par les lectures notées.
        reading: (read_stats_since <= window_start).then_some(Reading {
            received: p.recent,
            read: p.opened.min(p.recent),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_797_508_800;
    const DAY: i64 = DAY_SECS;

    fn publications(recent: u32, age_days: i64) -> Publications {
        Publications {
            source_id: 1,
            created_at: NOW - age_days * DAY,
            last_article_at: None,
            oldest_at: None,
            recent,
            opened: 0,
        }
    }

    fn state(interval: Option<u32>) -> ScheduleState {
        ScheduleState {
            source_id: 1,
            last_fetched_at: Some(NOW),
            interval_minutes: interval,
            consecutive_failures: 0,
            retry_after_until: None,
            min_interval_minutes: 5,
        }
    }

    fn of(p: &Publications, s: &ScheduleState) -> SourceHealth {
        assess(p, s, 30, NOW, (window_start(NOW, 0), 0))
    }

    #[test]
    fn le_rythme_se_mesure_sur_la_periode_connue() {
        assert_eq!(of(&publications(28, 100), &state(None)).per_week, Some(7.0));
        // Source ajoutée il y a 7 jours.
        assert_eq!(of(&publications(14, 7), &state(None)).per_week, Some(14.0));
        // Ajoutée hier, mais son flux remonte à 14 jours.
        let with_history = Publications {
            oldest_at: Some(NOW - 14 * DAY),
            ..publications(14, 1)
        };
        assert_eq!(of(&with_history, &state(None)).per_week, Some(7.0));
        assert_eq!(of(&publications(3, 2), &state(None)).per_week, None);
    }

    #[test]
    fn la_periode_ne_depasse_pas_la_conservation() {
        assert_eq!(window_start(NOW, 0), NOW - 28 * DAY);
        assert_eq!(window_start(NOW, 90), NOW - 28 * DAY);
        assert_eq!(window_start(NOW, 7), NOW - 7 * DAY);
    }

    #[test]
    fn l_intervalle_conseille_suit_le_rythme() {
        let suggested =
            |recent, interval| of(&publications(recent, 100), &state(interval)).suggested_minutes;
        // Rien, ou un article par semaine : une fois par jour suffit.
        assert_eq!(suggested(0, None), Some(1440));
        assert_eq!(suggested(4, None), Some(1440));
        assert_eq!(suggested(4, Some(1440)), None);
        // Dix par jour : toutes les heures ; 30 minutes en est assez proche.
        assert_eq!(suggested(280, None), None);
        assert_eq!(suggested(280, Some(1440)), Some(60));
        assert_eq!(suggested(u32::MAX, Some(180)), Some(15));
    }

    #[test]
    fn le_minimum_du_type_de_source_est_respecte() {
        let page = ScheduleState {
            min_interval_minutes: 180,
            ..state(Some(1440))
        };
        let health = of(&publications(2800, 100), &page);
        assert_eq!(health.suggested_minutes, Some(180));
        assert_eq!(
            of(
                &publications(0, 100),
                &ScheduleState {
                    interval_minutes: None,
                    ..page
                }
            )
            .interval_minutes,
            180
        );
    }

    #[test]
    fn pas_de_conseil_sans_recul_ni_pour_une_source_en_panne() {
        assert_eq!(
            of(&publications(0, 2), &state(None)).suggested_minutes,
            None
        );
        for s in [
            ScheduleState {
                consecutive_failures: 1,
                ..state(None)
            },
            ScheduleState {
                last_fetched_at: None,
                ..state(None)
            },
        ] {
            assert_eq!(of(&publications(0, 100), &s).suggested_minutes, None);
        }
    }

    #[test]
    fn la_lecture_n_est_donnee_que_si_toute_la_periode_est_notee() {
        let p = Publications {
            opened: 3,
            ..publications(40, 100)
        };
        let start = window_start(NOW, 0);
        let reading = |since| assess(&p, &state(None), 30, NOW, (start, since)).reading;
        assert_eq!(
            reading(0),
            Some(Reading {
                received: 40,
                read: 3
            })
        );
        assert_eq!(
            reading(start),
            Some(Reading {
                received: 40,
                read: 3
            })
        );
        assert_eq!(reading(start + 1), None, "notée depuis trop peu de temps");
    }
}
