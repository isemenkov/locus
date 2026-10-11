//! Shader sources, embedded at build time. Compiled by `gles`.

pub const BORDER_FILE: &str = "shaders/border.frag";
pub const BORDER: &str = include_str!("../shaders/border.frag");

pub const ROUNDED_CLIP_FILE: &str = "shaders/rounded_clip.frag";
pub const ROUNDED_CLIP: &str = include_str!("../shaders/rounded_clip.frag");

/// The uniforms `gles` sets beyond Smithay's own, by shader.
pub const BORDER_UNIFORMS: [&str; 4] = ["color", "radius_outer", "radius_inner", "width"];
pub const ROUNDED_CLIP_UNIFORMS: [&str; 3] = ["geo_size", "input_to_geo", "radius"];

#[cfg(test)]
mod tests {
    use super::*;

    fn declares(source: &str, uniform: &str) -> bool {
        source.lines().any(|line| {
            let line = line.trim();
            line.starts_with("uniform ")
                && line.trim_end_matches(';').split_whitespace().last() == Some(uniform)
        })
    }

    #[test]
    fn border_declares_its_uniforms_and_smithays() {
        assert!(
            !BORDER
                .lines()
                .any(|l| l.trim_start().starts_with("#version")),
            "Smithay prepends it"
        );
        for uniform in BORDER_UNIFORMS.iter().chain(&["size", "alpha"]) {
            assert!(declares(BORDER, uniform), "{BORDER_FILE}: {uniform}");
        }
        assert!(BORDER.contains("varying vec2 v_coords;"));
    }

    #[test]
    fn rounded_clip_declares_its_uniforms_and_smithays() {
        assert!(ROUNDED_CLIP.starts_with("#version 100\n"));
        assert!(
            ROUNDED_CLIP.contains("//_DEFINES_"),
            "Smithay inserts its variant defines there"
        );
        for uniform in ROUNDED_CLIP_UNIFORMS.iter().chain(&["tex", "alpha"]) {
            assert!(
                declares(ROUNDED_CLIP, uniform),
                "{ROUNDED_CLIP_FILE}: {uniform}"
            );
        }
        for define in ["EXTERNAL", "NO_ALPHA", "DEBUG_FLAGS"] {
            assert!(ROUNDED_CLIP.contains(define), "{define}");
        }
    }

    #[test]
    fn both_support_the_debug_tint() {
        for source in [BORDER, ROUNDED_CLIP] {
            assert!(declares(source, "tint"));
        }
    }
}
