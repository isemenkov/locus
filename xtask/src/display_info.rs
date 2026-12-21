use std::process::Command;

use anyhow::{Context, Result, bail};

/// Fails when the `locus` binary imports a libdisplay-info function outside
/// `di_info_*`.
///
/// The `libdisplay-info` crate only has bindings for the 0.3 headers, while
/// the dev container and hosts ship 0.4. The `info.h` functions kept their
/// ABI; the CTA, EDID and `DisplayID` ones did not, so calling them through
/// the 0.3 bindings is undefined behaviour.
pub(crate) fn run() -> Result<()> {
    crate::cargo(&["build", "-p", "locus", "--bin", "locus"])?;
    let bin = crate::target_dir().join("debug").join("locus");
    println!("$ nm -D --undefined-only {}", bin.display());
    let output = Command::new("nm")
        .args(["-D", "--undefined-only"])
        .arg(&bin)
        .output()
        .context("spawning nm")?;
    if !output.status.success() {
        bail!(
            "nm {} failed ({}): {}",
            bin.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let listing = String::from_utf8(output.stdout).context("nm output is not UTF-8")?;
    let foreign = outside_info(&listing);
    if !foreign.is_empty() {
        bail!(
            "locus imports libdisplay-info functions the crate's 0.3 bindings do not match \
             in the 0.4 library: {}",
            foreign.join(", ")
        );
    }
    Ok(())
}

fn outside_info(listing: &str) -> Vec<&str> {
    listing
        .lines()
        .filter_map(|line| line.split_whitespace().last())
        .map(|symbol| symbol.split('@').next().unwrap_or(symbol))
        .filter(|symbol| symbol.starts_with("di_") && !symbol.starts_with("di_info_"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_functions_pass() {
        let listing = "                 U di_info_get_make\n\
                       \x20                U di_info_parse_edid\n\
                       \x20                U memcpy@GLIBC_2.14\n";
        assert_eq!(outside_info(listing), Vec::<&str>::new());
    }

    #[test]
    fn other_display_info_functions_fail() {
        let listing = "                 U di_info_get_make\n\
                       \x20                U di_cta_vic_get_timing\n\
                       \x20                U di_edid_get_vendor_product\n";
        assert_eq!(
            outside_info(listing),
            ["di_cta_vic_get_timing", "di_edid_get_vendor_product"]
        );
    }
}
