use std::fmt;
use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::mutants::MUTATED;

pub(crate) const NEXTEST_CONFIG: &str = ".config/nextest.toml";
// nextest's store dir is target/nextest under the workspace root, not
// under CARGO_TARGET_DIR.
pub(crate) const CI_JUNIT: &str = "target/nextest/ci/junit.xml";
const PROFILE: &str = "mutants";

pub(crate) fn run(args: &[String]) -> Result<()> {
    let [junit] = args else {
        bail!("usage: cargo xtask slow-tests <junit.xml>");
    };
    check(Path::new(NEXTEST_CONFIG), Path::new(junit))
}

pub(crate) fn check(config: &Path, junit: &Path) -> Result<()> {
    let config =
        fs::read_to_string(config).with_context(|| format!("reading {}", config.display()))?;
    let report =
        fs::read_to_string(junit).with_context(|| format!("reading {}", junit.display()))?;
    let limits = Limits::parse(&config)?;
    let timings = timings(&report)?;
    let slow = over_budget(&limits, &timings);
    let checked = timings.iter().filter(|t| is_pure(&t.package)).count();
    if slow.is_empty() {
        println!(
            "slow-tests: {checked} pure-crate tests, each within half its `{PROFILE}` nextest limit"
        );
        return Ok(());
    }
    for s in &slow {
        eprintln!("{s}");
    }
    bail!(
        "{} pure-crate test(s) took over half their `{PROFILE}` nextest limit; a mutation run would fail its baseline on a slower server",
        slow.len()
    )
}

fn is_pure(package: &str) -> bool {
    MUTATED.contains(&package)
}

#[derive(Debug, PartialEq)]
struct Limits {
    default: Option<Duration>,
    overrides: Vec<Override>,
}

#[derive(Debug, PartialEq)]
struct Override {
    package: Option<String>,
    binary: Option<String>,
    limit: Option<Duration>,
}

impl Override {
    fn matches(&self, package: &str, binary: &str) -> bool {
        self.package.as_deref().is_none_or(|p| p == package)
            && self.binary.as_deref().is_none_or(|b| b == binary)
    }
}

impl Limits {
    fn parse(config: &str) -> Result<Self> {
        let table: toml::Table = config.parse().context("parsing the nextest config")?;
        let profiles = table.get("profile").and_then(toml::Value::as_table);
        let profile = |name: &str| {
            profiles
                .and_then(|p| p.get(name))
                .and_then(toml::Value::as_table)
        };
        let mutants = profile(PROFILE)
            .with_context(|| format!("the nextest config has no `{PROFILE}` profile"))?;
        let default = match mutants
            .get("slow-timeout")
            .or_else(|| profile("default").and_then(|d| d.get("slow-timeout")))
        {
            Some(value) => limit(value)?,
            None => None,
        };
        let mut overrides = Vec::new();
        for o in mutants
            .get("overrides")
            .and_then(toml::Value::as_array)
            .map_or(&[][..], Vec::as_slice)
        {
            let Some(timeout) = o.get("slow-timeout") else {
                continue;
            };
            if o.get("platform").is_some() {
                bail!(
                    "a `{PROFILE}` override with slow-timeout has a platform filter, which slow-tests cannot evaluate"
                );
            }
            let filter = o
                .get("filter")
                .and_then(toml::Value::as_str)
                .with_context(|| {
                    format!("a `{PROFILE}` override with slow-timeout has no filter")
                })?;
            let (package, binary) = parse_filter(filter)?;
            overrides.push(Override {
                package,
                binary,
                limit: limit(timeout)?,
            });
        }
        Ok(Self { default, overrides })
    }

    fn for_test(&self, package: &str, binary: &str) -> Option<Duration> {
        self.overrides
            .iter()
            .find(|o| o.matches(package, binary))
            .map_or(self.default, |o| o.limit)
    }
}

/// The time after which nextest terminates a test: `period` times
/// `terminate-after`; none when the test is never terminated.
fn limit(value: &toml::Value) -> Result<Option<Duration>> {
    match value {
        toml::Value::String(_) => Ok(None),
        toml::Value::Table(t) => {
            let period = t
                .get("period")
                .and_then(toml::Value::as_str)
                .context("slow-timeout has no period")?;
            let period = parse_duration(period)?;
            match t.get("terminate-after") {
                None => Ok(None),
                Some(n) => {
                    let n = n
                        .as_integer()
                        .and_then(|n| u32::try_from(n).ok())
                        .context("terminate-after is not a positive whole number")?;
                    Ok(Some(period * n))
                }
            }
        }
        other => bail!("slow-timeout is neither a duration nor a table: {other}"),
    }
}

fn parse_duration(text: &str) -> Result<Duration> {
    let mut total = Duration::ZERO;
    let mut parts = text.split_whitespace().peekable();
    if parts.peek().is_none() {
        bail!("empty duration");
    }
    for part in parts {
        let split = part
            .find(|c: char| !c.is_ascii_digit())
            .with_context(|| format!("duration `{text}` has a number without a unit"))?;
        let (number, unit) = part.split_at(split);
        let number: u64 = number
            .parse()
            .with_context(|| format!("duration `{text}` has no number before `{unit}`"))?;
        total += match unit {
            "ms" => Duration::from_millis(number),
            "s" => Duration::from_secs(number),
            "m" => Duration::from_secs(number * 60),
            "h" => Duration::from_secs(number * 3600),
            _ => bail!("duration `{text}` has an unknown unit `{unit}`"),
        };
    }
    Ok(total)
}

fn parse_filter(filter: &str) -> Result<(Option<String>, Option<String>)> {
    let unsupported = || {
        anyhow::anyhow!(
            "unsupported `{PROFILE}` override filter `{filter}`: slow-tests reads only package(name) and binary(name) joined by &"
        )
    };
    let mut package = None;
    let mut binary = None;
    for term in filter.split('&').map(str::trim) {
        let (slot, inner) = if let Some(rest) = term.strip_prefix("package(") {
            (&mut package, rest)
        } else if let Some(rest) = term.strip_prefix("binary(") {
            (&mut binary, rest)
        } else {
            return Err(unsupported());
        };
        let name = inner.strip_suffix(')').ok_or_else(unsupported)?.trim();
        let plain = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !plain || slot.is_some() {
            return Err(unsupported());
        }
        *slot = Some(name.to_owned());
    }
    Ok((package, binary))
}

#[derive(Debug, PartialEq)]
struct Timing {
    package: String,
    binary: String,
    binary_id: String,
    test: String,
    time: Duration,
}

/// The package and nextest binary name of a binary id: `pkg` (the
/// library, named with `_`), `pkg::name` or `pkg::kind/name`.
fn split_binary_id(id: &str) -> (String, String) {
    match id.split_once("::") {
        None => (id.to_owned(), id.replace('-', "_")),
        Some((package, rest)) => {
            let name = rest.rsplit_once('/').map_or(rest, |(_, n)| n);
            (package.to_owned(), name.to_owned())
        }
    }
}

fn timings(report: &str) -> Result<Vec<Timing>> {
    let doc = roxmltree::Document::parse(report).context("parsing the JUnit report")?;
    let mut out = Vec::new();
    for case in doc.descendants().filter(|n| n.has_tag_name("testcase")) {
        if case.children().any(|c| c.has_tag_name("skipped")) {
            continue;
        }
        let binary_id = case
            .attribute("classname")
            .context("a JUnit testcase has no classname")?;
        let test = case
            .attribute("name")
            .context("a JUnit testcase has no name")?;
        let time = case
            .attribute("time")
            .context("a JUnit testcase has no time")?;
        let seconds: f64 = time
            .parse()
            .with_context(|| format!("JUnit time `{time}` of {binary_id} {test}"))?;
        let time = Duration::try_from_secs_f64(seconds)
            .with_context(|| format!("JUnit time `{time}` of {binary_id} {test}"))?;
        let (package, binary) = split_binary_id(binary_id);
        out.push(Timing {
            package,
            binary,
            binary_id: binary_id.to_owned(),
            test: test.to_owned(),
            time,
        });
    }
    Ok(out)
}

#[derive(Debug, PartialEq)]
struct Slow {
    binary_id: String,
    test: String,
    time: Duration,
    limit: Duration,
}

impl fmt::Display for Slow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {}: {:.1} s, over half its {:.1} s `{PROFILE}` limit",
            self.binary_id,
            self.test,
            self.time.as_secs_f64(),
            self.limit.as_secs_f64()
        )
    }
}

fn over_budget(limits: &Limits, timings: &[Timing]) -> Vec<Slow> {
    timings
        .iter()
        .filter(|t| is_pure(&t.package))
        .filter_map(|t| {
            let limit = limits.for_test(&t.package, &t.binary)?;
            (t.time > limit / 2).then(|| Slow {
                binary_id: t.binary_id.clone(),
                test: t.test.clone(),
                time: t.time,
                limit,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    const CONFIG: &str = r#"
[profile.default]
slow-timeout = { period = "60s", terminate-after = 5 }

[profile.mutants]
slow-timeout = { period = "5s", terminate-after = 1 }

[[profile.mutants.overrides]]
filter = "package(locus-wm) & binary(invariants)"
slow-timeout = { period = "20s", terminate-after = 3 }

[[profile.mutants.overrides]]
filter = "test(=anything) | all()"
retries = 2
"#;

    fn report(cases: &[(&str, &str, &str)]) -> String {
        let mut xml = String::from(r#"<?xml version="1.0"?><testsuites name="nextest-run">"#);
        for (id, name, time) in cases {
            write!(
                xml,
                r#"<testsuite name="{id}"><testcase name="{name}" classname="{id}" time="{time}"/></testsuite>"#
            )
            .unwrap();
        }
        xml.push_str("</testsuites>");
        xml
    }

    fn slow(cases: &[(&str, &str, &str)]) -> Vec<Slow> {
        let limits = Limits::parse(CONFIG).unwrap();
        over_budget(&limits, &timings(&report(cases)).unwrap())
    }

    #[test]
    fn parses_default_and_override() {
        let limits = Limits::parse(CONFIG).unwrap();
        assert_eq!(limits.default, Some(Duration::from_secs(5)));
        assert_eq!(
            limits.overrides,
            vec![Override {
                package: Some("locus-wm".into()),
                binary: Some("invariants".into()),
                limit: Some(Duration::from_secs(60)),
            }]
        );
    }

    #[test]
    fn test_over_half_the_limit_fails() {
        let found = slow(&[("locus-rules", "prefilter::big", "2.6")]);
        assert_eq!(
            found,
            vec![Slow {
                binary_id: "locus-rules".into(),
                test: "prefilter::big".into(),
                time: Duration::from_millis(2600),
                limit: Duration::from_secs(5),
            }]
        );
        assert_eq!(
            found[0].to_string(),
            "locus-rules prefilter::big: 2.6 s, over half its 5.0 s `mutants` limit"
        );
    }

    #[test]
    fn test_at_half_the_limit_passes() {
        assert_eq!(
            slow(&[
                ("locus-core", "a", "2.5"),
                ("locus-core::model", "b", "0.1")
            ]),
            Vec::<Slow>::new()
        );
    }

    #[test]
    fn override_applies_to_its_binary_only() {
        assert_eq!(
            slow(&[("locus-wm::invariants", "random", "29.9")]),
            Vec::<Slow>::new()
        );
        assert_eq!(slow(&[("locus-wm::invariants", "random", "30.1")]).len(), 1);
        assert_eq!(slow(&[("locus-wm", "unit", "3.0")]).len(), 1);
        assert_eq!(slow(&[("locus-wm::pending", "x", "3.0")]).len(), 1);
    }

    #[test]
    fn non_pure_crate_is_ignored() {
        assert_eq!(
            slow(&[("locus-compositor::headless", "frame", "40")]),
            Vec::<Slow>::new()
        );
        assert_eq!(slow(&[("xtask", "x", "40")]), Vec::<Slow>::new());
    }

    #[test]
    fn skipped_test_is_ignored() {
        let xml = r#"<testsuites><testsuite name="locus-core"><testcase name="a" classname="locus-core" time="9"><skipped/></testcase></testsuite></testsuites>"#;
        let limits = Limits::parse(CONFIG).unwrap();
        assert_eq!(
            over_budget(&limits, &timings(xml).unwrap()),
            Vec::<Slow>::new()
        );
    }

    #[test]
    fn library_binary_name_uses_underscores() {
        assert_eq!(
            split_binary_id("locus-wm"),
            ("locus-wm".into(), "locus_wm".into())
        );
        assert_eq!(
            split_binary_id("locus-wm::invariants"),
            ("locus-wm".into(), "invariants".into())
        );
        assert_eq!(
            split_binary_id("locus-wm::bin/replay"),
            ("locus-wm".into(), "replay".into())
        );
    }

    #[test]
    fn unknown_filter_form_is_rejected() {
        for filter in [
            "package(locus-*)",
            "package(locus-wm) | binary(invariants)",
            "test(=x)",
            "binary(=invariants)",
            "package(a) & package(b)",
            "binary(invariants",
        ] {
            let config = format!(
                "[profile.mutants]\nslow-timeout = \"5s\"\n[[profile.mutants.overrides]]\nfilter = \"{filter}\"\nslow-timeout = {{ period = \"20s\", terminate-after = 3 }}\n"
            );
            let err = Limits::parse(&config).unwrap_err().to_string();
            assert!(err.contains("unsupported"), "{filter}: {err}");
        }
    }

    #[test]
    fn profile_without_timeout_inherits_default() {
        let limits = Limits::parse(
            "[profile.default]\nslow-timeout = { period = \"2s\", terminate-after = 2 }\n[profile.mutants]\nfail-fast = true\n",
        )
        .unwrap();
        assert_eq!(limits.default, Some(Duration::from_secs(4)));
    }

    #[test]
    fn timeout_without_terminate_has_no_limit() {
        let limits = Limits::parse("[profile.mutants]\nslow-timeout = \"5s\"\n").unwrap();
        assert_eq!(limits.default, None);
        let timings = timings(&report(&[("locus-core", "a", "100")])).unwrap();
        assert_eq!(over_budget(&limits, &timings), Vec::<Slow>::new());
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("5s").unwrap(), Duration::from_secs(5));
        assert_eq!(parse_duration("500ms").unwrap(), Duration::from_millis(500));
        assert_eq!(parse_duration("1m 30s").unwrap(), Duration::from_secs(90));
        assert_eq!(parse_duration("2h").unwrap(), Duration::from_secs(7200));
        assert!(parse_duration("5").is_err());
        assert!(parse_duration("5x").is_err());
        assert!(parse_duration("").is_err());
    }

    #[test]
    fn missing_mutants_profile_is_an_error() {
        assert!(Limits::parse("[profile.default]\n").is_err());
    }

    #[test]
    fn real_config_parses() {
        let config = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join(NEXTEST_CONFIG),
        )
        .unwrap();
        let limits = Limits::parse(&config).unwrap();
        assert_eq!(limits.default, Some(Duration::from_secs(5)));
        assert_eq!(
            limits.for_test("locus-wm", "invariants"),
            Some(Duration::from_secs(60))
        );
    }
}
