//! Image de fond choisie sur ce PC.
//!
//! Le fichier est lu par Rust et réduit par la fenêtre, qui en rend un JPEG :
//! l'original n'est ni modifié ni gardé, et ses métadonnées (lieu, appareil) ne
//! suivent pas. L'image reste dans la base ; elle n'est jamais envoyée.

use std::path::Path;

use base64::{Engine, engine::general_purpose::STANDARD};

use crate::transfer::read_capped;

pub const EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
/// Fichier choisi.
const MAX_FILE_BYTES: usize = 15 * 1024 * 1024;
/// Image réduite, gardée dans la base.
pub const MAX_KEPT_BYTES: usize = 1536 * 1024;

const JPEG_URL: &str = "data:image/jpeg;base64,";

/// Type d'après les premiers octets : l'extension ne prouve rien.
fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Lit l'image choisie, en adresse `data:`.
pub fn read_image(path: &Path) -> Result<String, String> {
    let bytes = read_capped(path, MAX_FILE_BYTES)?;
    let kind = image_type(&bytes).ok_or("ce fichier n'est pas une image JPEG, PNG ou WebP")?;
    Ok(format!("data:{kind};base64,{}", STANDARD.encode(bytes)))
}

/// Vérifie l'image réduite rendue par la fenêtre.
pub fn check_kept(url: &str) -> Result<(), String> {
    let encoded = url.strip_prefix(JPEG_URL).ok_or("image refusée")?;
    if encoded.len() > MAX_KEPT_BYTES.div_ceil(3) * 4 {
        return Err("image trop grosse".to_owned());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| "image refusée")?;
    match image_type(&bytes) {
        Some("image/jpeg") => Ok(()),
        _ => Err("image refusée".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JPEG: [u8; 5] = [0xFF, 0xD8, 0xFF, 0xE0, 0];

    #[test]
    fn le_type_vient_du_contenu_et_non_du_nom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fond.png");
        for (content, kind) in [
            (&JPEG[..], "image/jpeg"),
            (b"\x89PNG\r\n\x1a\n....", "image/png"),
            (b"RIFF\0\0\0\0WEBPVP8 ", "image/webp"),
        ] {
            std::fs::write(&path, content).unwrap();
            let url = read_image(&path).unwrap();
            assert!(url.starts_with(&format!("data:{kind};base64,")), "{url}");
        }
        for refused in [
            &b"<svg onload='x'/>"[..],
            b"GIF89a",
            b"RIFF\0\0\0\0WAVE",
            b"",
        ] {
            std::fs::write(&path, refused).unwrap();
            assert!(read_image(&path).unwrap_err().contains("JPEG"));
        }
        std::fs::write(&path, vec![0xFF; MAX_FILE_BYTES + 1]).unwrap();
        assert!(read_image(&path).unwrap_err().contains("trop gros"));
        assert!(read_image(&dir.path().join("absent.png")).is_err());
    }

    #[test]
    fn seul_un_jpeg_de_taille_bornee_est_garde() {
        let url = |bytes: &[u8]| format!("{JPEG_URL}{}", STANDARD.encode(bytes));
        check_kept(&url(&JPEG)).unwrap();
        let mut big = JPEG.to_vec();
        big.resize(MAX_KEPT_BYTES, 0);
        check_kept(&url(&big)).unwrap();
        big.resize(MAX_KEPT_BYTES + 3, 0);
        assert!(check_kept(&url(&big)).unwrap_err().contains("trop grosse"));
        for refused in [
            String::new(),
            "https://evil.fr/a.jpg".to_owned(),
            url(b"<svg/>"),
            format!("{}\")", url(&JPEG)),
            url(&JPEG).replace("jpeg", "svg+xml"),
        ] {
            assert!(check_kept(&refused).is_err(), "{refused}");
        }
    }
}
