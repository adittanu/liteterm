//! OSC 52: a terminal program asks the terminal to set the clipboard.
//!   ESC ] 52 ; <targets> ; <base64 text> BEL
//! TUIs such as opencode, Claude Code, Neovim and tmux copy this way, and
//! over SSH it is the only way their copy can reach this computer.

use base64::Engine;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

/// The text to put on the clipboard, or `None` when the request is not a write
pub fn osc52_text(data: &str) -> Option<String> {
    let payload: String = data.split_once(';')?.1.chars().filter(|c| !c.is_whitespace()).collect();
    // "?" asks the terminal to send the clipboard back. Never answered: a
    // remote host has no business reading this computer's clipboard. An empty
    // payload asks to clear it; leaving the clipboard alone is safer.
    if payload.is_empty() || payload == "?" {
        return None;
    }
    let any_padding = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    any_padding.decode(payload).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

#[cfg(test)]
mod tests {
    use super::osc52_text;

    #[test]
    fn writes_only() {
        assert_eq!(osc52_text("c;aGVsbG8=").as_deref(), Some("hello"));
        assert_eq!(osc52_text("c;aGVs\nbG8").as_deref(), Some("hello"));
        assert_eq!(osc52_text("c;?"), None);
        assert_eq!(osc52_text("c;"), None);
        assert_eq!(osc52_text("nothing"), None);
        assert_eq!(osc52_text("c;***"), None);
    }
}
