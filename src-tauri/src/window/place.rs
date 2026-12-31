//! Place de la fenêtre : lue, gardée en base et rendue à l'ouverture (TAY-78).
//! Propre à cet ordinateur, elle n'est pas dans les sauvegardes.

use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{
    LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize, Position, Runtime, Size,
    WebviewWindow, Window,
};

/// macOS place les fenêtres en points, les mêmes sur tous les écrans ; Windows
/// en pixels. La place est gardée dans l'unité du système, sinon elle change en
/// passant d'un écran Retina à un écran ordinaire.
const IN_POINTS: bool = cfg!(target_os = "macos");

/// Plus petite fenêtre permise (`tauri.conf.json`).
const MIN_SIZE: (i32, i32) = (800, 560);
/// Au-delà, une valeur relue n'est pas une vraie place.
const MAX_LENGTH: i32 = 32_767;

fn in_system_unit(physical: i32, scale: f64) -> i32 {
    if IN_POINTS && scale > 0.0 {
        // Un nombre trop grand est ramené au plus grand entier.
        #[allow(clippy::cast_possible_truncation)]
        let points = (f64::from(physical) / scale).round() as i32;
        points
    } else {
        physical
    }
}

fn length(value: u32, scale: f64) -> i32 {
    in_system_unit(i32::try_from(value).unwrap_or(i32::MAX), scale)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    maximized: bool,
}

/// Un écran, dans la même unité que `Place`.
#[derive(Debug, Clone, Copy)]
struct Screen {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Place {
    /// `None` si la fenêtre est réduite ou en plein écran : sa position ne veut
    /// alors rien dire.
    pub(super) fn of<R: Runtime>(window: &Window<R>) -> Option<Self> {
        if window.is_minimized().unwrap_or(true) || window.is_fullscreen().unwrap_or(true) {
            return None;
        }
        let scale = window.scale_factor().ok()?;
        let position = window.outer_position().ok()?;
        let size = window.inner_size().ok()?;
        Some(Self {
            x: in_system_unit(position.x, scale),
            y: in_system_unit(position.y, scale),
            width: length(size.width, scale),
            height: length(size.height, scale),
            maximized: window.is_maximized().ok()?,
        })
    }

    pub(super) fn restore<R: Runtime>(self, window: &WebviewWindow<R>) {
        // Un écran débranché depuis : la fenêtre reste à sa place par défaut.
        let on_screen = window.available_monitors().is_ok_and(|monitors| {
            monitors.iter().any(|m| {
                let scale = m.scale_factor();
                self.starts_on(Screen {
                    x: in_system_unit(m.position().x, scale),
                    y: in_system_unit(m.position().y, scale),
                    width: length(m.size().width, scale),
                    height: length(m.size().height, scale),
                })
            })
        });
        if on_screen {
            let _ = window.set_position(self.position());
            let _ = window.set_size(self.size());
        }
        if self.maximized {
            let _ = window.maximize();
        }
    }

    fn position(self) -> Position {
        if IN_POINTS {
            LogicalPosition::new(self.x, self.y).into()
        } else {
            PhysicalPosition::new(self.x, self.y).into()
        }
    }

    fn size(self) -> Size {
        let (width, height) = (self.width.unsigned_abs(), self.height.unsigned_abs());
        if IN_POINTS {
            LogicalSize::new(width, height).into()
        } else {
            PhysicalSize::new(width, height).into()
        }
    }

    /// Le haut de la fenêtre, par où on la déplace, est-il sur cet écran ?
    fn starts_on(self, screen: Screen) -> bool {
        const MARGIN: i64 = 50;
        let inside = |at: i32, start: i32, length: i32| {
            let offset = i64::from(at) - i64::from(start);
            offset >= -MARGIN && offset + MARGIN < i64::from(length)
        };
        inside(self.x, screen.x, screen.width) && inside(self.y, screen.y, screen.height)
    }

    pub(super) fn to_text(self) -> String {
        let Self {
            x,
            y,
            width,
            height,
            maximized,
        } = self;
        format!("{x} {y} {width} {height} {}", u8::from(maximized))
    }

    /// `None` pour une valeur abîmée : la fenêtre prend sa place par défaut.
    fn from_text(text: &str) -> Option<Self> {
        let values: Vec<i32> = text
            .split(' ')
            .map(|v| v.parse().ok())
            .collect::<Option<_>>()?;
        let [x, y, width, height, maximized @ (0 | 1)] = values[..] else {
            return None;
        };
        let valid = (MIN_SIZE.0..=MAX_LENGTH).contains(&width)
            && (MIN_SIZE.1..=MAX_LENGTH).contains(&height);
        valid.then_some(Self {
            x,
            y,
            width,
            height,
            maximized: maximized == 1,
        })
    }
}

#[derive(Default)]
struct State {
    last: Option<Place>,
    /// Ce qui est en base.
    saved: Option<Place>,
    /// Déplacements vus, pour savoir quand la fenêtre est posée.
    moves: u64,
    waiting: bool,
}

/// Dernière place connue de la fenêtre.
#[derive(Default)]
pub struct LastPlace(Mutex<State>);

impl LastPlace {
    /// Place enregistrée par `to_text`, telle que relue en base.
    pub fn from_saved(text: Option<&str>) -> Self {
        let last = text.and_then(Place::from_text);
        Self(Mutex::new(State {
            last,
            saved: last,
            ..State::default()
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn get(&self) -> Option<Place> {
        self.state().last
    }

    /// Agrandie, la fenêtre garde aussi la taille qu'elle avait avant.
    pub(super) fn set(&self, place: Place) {
        let mut state = self.state();
        state.last = Some(match state.last {
            Some(before) if place.maximized => Place {
                maximized: true,
                ..before
            },
            _ => place,
        });
    }

    /// La place à écrire en base, si elle a changé depuis la dernière fois.
    pub(super) fn to_save(&self) -> Option<Place> {
        let mut state = self.state();
        if state.last == state.saved {
            return None;
        }
        state.saved = state.last;
        state.last
    }

    /// La fenêtre bouge. Vrai si personne n'attend encore qu'elle se pose.
    pub(super) fn moved(&self) -> bool {
        let mut state = self.state();
        state.moves += 1;
        !std::mem::replace(&mut state.waiting, true)
    }

    pub(super) fn moves(&self) -> u64 {
        self.state().moves
    }

    /// Rien n'a bougé depuis `seen` : l'attente est finie.
    pub(super) fn settled(&self, seen: u64) -> bool {
        let mut state = self.state();
        if state.moves == seen {
            state.waiting = false;
        }
        state.moves == seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(x: i32, y: i32, width: i32, maximized: bool) -> Place {
        Place {
            x,
            y,
            width,
            height: 800,
            maximized,
        }
    }

    #[test]
    fn la_fenetre_ne_revient_que_sur_un_ecran_present() {
        let on = |x, y, left| {
            place(x, y, 1200, false).starts_on(Screen {
                x: left,
                y: 0,
                width: 1920,
                height: 1080,
            })
        };
        assert!(on(100, 100, 0));
        assert!(on(-8, 0, 0), "bords invisibles de Windows");
        assert!(on(-1800, 10, -1920), "écran de gauche");
        assert!(!on(-1800, 10, 0), "écran débranché");
        assert!(!on(1900, 10, 0));
        assert!(!on(100, 1070, 0));
        assert!(!on(i32::MIN, i32::MAX, 0));
    }

    #[test]
    fn une_fenetre_agrandie_garde_sa_taille_d_avant() {
        let last = LastPlace::default();
        last.set(place(10, 10, 900, false));
        last.set(place(-8, -8, 1936, true));
        assert_eq!(last.get(), Some(place(10, 10, 900, true)));
        last.set(place(20, 20, 1000, false));
        assert_eq!(last.get(), Some(place(20, 20, 1000, false)));
    }

    #[test]
    fn la_place_se_relit_et_une_valeur_abimee_est_ignoree() {
        for p in [place(-1800, 25, 900, false), place(0, 0, 1200, true)] {
            assert_eq!(Place::from_text(&p.to_text()), Some(p));
            assert_eq!(LastPlace::from_saved(Some(&p.to_text())).get(), Some(p));
        }
        for bad in [
            "",
            "10 10 900 800",
            "10 10 900 800 2",
            "10 10 900 800 1 0",
            "10 10 799 800 0",
            "10 10 900 559 0",
            "10 10 900 40000 0",
            "10 10 -900 800 0",
            "99999999999 10 900 800 0",
            "a b c d e",
        ] {
            assert_eq!(Place::from_text(bad), None, "{bad}");
        }
        assert_eq!(LastPlace::from_saved(None).get(), None);
    }

    #[test]
    fn la_place_n_est_ecrite_que_si_elle_change() {
        let last = LastPlace::from_saved(Some("10 10 900 800 0"));
        assert_eq!(last.to_save(), None);
        last.set(place(10, 10, 900, false));
        assert_eq!(last.to_save(), None);
        last.set(place(30, 10, 900, false));
        assert_eq!(last.to_save(), Some(place(30, 10, 900, false)));
        assert_eq!(last.to_save(), None);
    }

    #[test]
    fn une_seule_attente_que_chaque_mouvement_prolonge() {
        let last = LastPlace::default();
        assert!(last.moved());
        assert!(!last.moved(), "une attente est déjà en cours");
        let seen = last.moves();
        assert!(!last.moved());
        assert!(!last.settled(seen), "elle a encore bougé");
        assert!(last.settled(last.moves()));
        assert!(last.moved(), "la suivante repart");
    }

    #[test]
    fn la_place_suit_l_unite_du_systeme() {
        let expected = if IN_POINTS { 600 } else { 1200 };
        assert_eq!(in_system_unit(1200, 2.0), expected);
        assert_eq!(in_system_unit(1200, 1.0), 1200);
        assert_eq!(in_system_unit(1200, 0.0), 1200);
    }

    #[test]
    fn la_taille_minimale_est_celle_de_la_configuration() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let window = &conf["app"]["windows"][0];
        assert_eq!(window["minWidth"], MIN_SIZE.0);
        assert_eq!(window["minHeight"], MIN_SIZE.1);
    }
}
