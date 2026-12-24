//! A host's picture: its own planet, or a tile with its system's logo or its
//! initials.

use super::logo;
use crate::icons::{self, Logo};
use crate::state::State;
use crate::theme::{R_MD, StyleExt, type_};
use liteterm_core::commands::avatar;
use liteterm_core::store::models::Host;
use rune::{Color, El, Pixels, SurfaceFit, SvgRasterOptions, el, row, svg_rgba_with_options, text};
use std::collections::HashMap;

#[derive(Default)]
pub struct Avatars {
    /// `None` while one is on its way
    planets: HashMap<i64, Option<Pixels>>,
    rail_art: Option<Pixels>,
}

/// Three device pixels a point, at the largest size shown
const PLANET_PX: u32 = 132;

fn rasterise(svg: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    svg_rgba_with_options(svg, &SvgRasterOptions::new(PLANET_PX)).ok()
}

impl Avatars {
    pub fn rail_art(&self) -> Option<&Pixels> {
        self.rail_art.as_ref()
    }
    pub fn set_rail_art(&mut self, (w, h, rgba): (u32, u32, Vec<u8>)) {
        self.rail_art = Some(Pixels::from_rgba(w, h, rgba));
    }
    /// The sample data brings its own
    #[cfg(feature = "fixtures")]
    pub fn set_planet(&mut self, host: i64, svg: &[u8]) {
        if let Some((w, h, px)) = rasterise(svg) {
            self.planets.insert(host, Some(Pixels::from_rgba(w, h, px)));
        }
    }
}

impl State {
    /// The clouds under the navigation, once decoded
    pub fn set_rail_art(&mut self, art: Option<(u32, u32, Vec<u8>)>) {
        if let Some(art) = art {
            self.avatars.set_rail_art(art);
        }
    }

    /// Get the planets of hosts that have none yet. One that didn't arrive (no
    /// network, say) is asked for again the next time the hosts page opens.
    pub fn avatars_wanted(&mut self) {
        let missing: Vec<i64> =
            self.data.hosts.iter().map(|h| h.id).filter(|id| !self.avatars.planets.contains_key(id)).collect();
        for id in missing {
            self.avatars.planets.insert(id, None);
            self.call(
                move |c| async move {
                    let svg = avatar::planet(&c.app, id).await?;
                    tokio::task::spawn_blocking(move || rasterise(&svg)).await.map_err(|e| e.to_string())
                },
                move |s, result, _| {
                    s.avatars.planets.remove(&id);
                    if let Ok(Some((w, h, px))) = result {
                        s.avatars.planets.insert(id, Some(Pixels::from_rgba(w, h, px)));
                    }
                },
            );
        }
    }
}

/// `PlanetAvatar`; [`os_avatar`] for a host whose planet can't be had
pub fn planet(s: &State, host: &Host, size: f32) -> El {
    planet_rounded(s, host, size, R_MD)
}

/// The same with other corners, which [`os_avatar`] doesn't get
pub fn planet_rounded(s: &State, host: &Host, size: f32, radius: f32) -> El {
    let t = s.theme();
    let Some(planet) = s.avatars.planets.get(&host.id) else {
        return os_avatar(s, &host.label, host.os.as_deref(), size);
    };
    let inside = size - 2.0;
    el().size(size, size).radius(radius).fill(t.bg_surface_2).border(1.0, t.border).children(planet.as_ref().map(|px| {
        el().absolute(1.0, 1.0).size(inside, inside).radius(radius - 1.0).pixels_fit(px, SurfaceFit::Fill)
    }))
}

fn os_logo(os: &str) -> Option<&'static Logo> {
    let key: String = os.to_lowercase().split_whitespace().collect();
    Some(match key.as_str() {
        "unknown" => return None,
        "ubuntu" => &icons::OS_UBUNTU,
        "debian" | "debian_linux" => &icons::OS_DEBIAN,
        "fedora" => &icons::OS_FEDORA,
        "centos" => &icons::OS_CENTOS,
        "alpine" => &icons::OS_ALPINELINUX,
        "arch" => &icons::OS_ARCHLINUX,
        "redhat" | "rhel" | "rocky" => &icons::OS_REDHAT,
        "opensuse" | "suse" => &icons::OS_OPENSUSE,
        "macos" | "darwin" => &icons::OS_APPLE,
        _ => &icons::OS_LINUX,
    })
}

fn initials(label: &str) -> String {
    let words: Vec<&str> =
        label.split(|c: char| c.is_whitespace() || matches!(c, '.' | '_' | '-')).filter(|w| !w.is_empty()).collect();
    match words[..] {
        [] => "?".into(),
        [one] => one.chars().take(2).collect::<String>().to_uppercase(),
        [a, b, ..] => a.chars().take(1).chain(b.chars().take(1)).collect::<String>().to_uppercase(),
    }
}

const HUES: [u32; 8] = [0x4a7ae8, 0x2a9d6e, 0xc2703d, 0xb0568f, 0x5c8ecf, 0x8a63c9, 0x3f97a8, 0xa85e56];

/// `OsAvatar`
pub fn os_avatar(s: &State, label: &str, os: Option<&str>, size: f32) -> El {
    let t = s.theme();
    let tile = row().size(size, size).items_center().justify_center().radius(R_MD);
    if let Some((os, l)) = os.and_then(|os| Some((os, os_logo(os)?))) {
        return tile.help(os.to_string()).child(logo(l, (size * 0.58).round()).color(t.text_2));
    }
    // From the shown name: in privacy mode, from its stand-in
    let shown = s.pv(label);
    let hash = shown.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c.into()));
    let font = (size * 0.34).round();
    tile.fill(Color::srgb(HUES[(hash % 8) as usize]))
        .help(os.unwrap_or(&shown).to_string())
        .child(text(initials(&shown)).font(type_(font, 400.0).w(700.0).tracking(font * 0.02)).color(Color::WHITE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_come_from_the_first_two_words() {
        assert_eq!(initials("prod-api"), "PA");
        assert_eq!(initials("bastion"), "BA");
        assert_eq!(initials("web 01.eu"), "W0");
        assert_eq!(initials("  "), "?");
    }
}
