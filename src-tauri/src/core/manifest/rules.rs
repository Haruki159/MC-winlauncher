use std::collections::HashMap;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Mojang rule used by libraries and arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub action: RuleAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<OsRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub features: Option<HashMap<String, bool>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    Allow,
    Disallow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OsRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
}

/// Execution environment used to evaluate Mojang rules.
#[derive(Debug, Clone)]
pub struct Environment {
    /// `windows`, `osx` or `linux` (the names Mojang manifests use).
    pub os_name: String,
    /// `std::env::consts::ARCH` value (`x86_64`, `aarch64`, `x86`, ...).
    pub os_arch: String,
    pub os_version: String,
    /// Feature flags (demo user, custom resolution, ...); unknown = false.
    pub features: HashMap<String, bool>,
}

impl Environment {
    pub fn current() -> Self {
        Self {
            os_name: os_name().to_owned(),
            os_arch: std::env::consts::ARCH.to_owned(),
            os_version: sysinfo::System::os_version().unwrap_or_default(),
            features: HashMap::new(),
        }
    }

    pub fn arch_bits(&self) -> &'static str {
        match self.os_arch.as_str() {
            "x86" | "i386" | "i586" | "i686" | "arm" | "armv7" => "32",
            _ => "64",
        }
    }

    /// Classifier of the native archive that matches this platform, used by
    /// modern manifests where natives are separate libraries named
    /// `group:artifact:version:natives-<platform>[-arch]` (e.g. `natives-windows-arm64`).
    pub fn native_classifier(&self) -> String {
        match (self.os_name.as_str(), self.os_arch.as_str()) {
            ("windows", "x86") | ("windows", "i686") | ("windows", "i386") => {
                "natives-windows-x86".to_owned()
            }
            ("windows", "aarch64") => "natives-windows-arm64".to_owned(),
            ("windows", _) => "natives-windows".to_owned(),
            ("osx", "aarch64") => "natives-macos-arm64".to_owned(),
            ("osx", _) => "natives-macos".to_owned(),
            ("linux", "x86") | ("linux", "i686") | ("linux", "i386") => {
                "natives-linux-x86".to_owned()
            }
            ("linux", "aarch64") => "natives-linux-arm64".to_owned(),
            _ => "natives-linux".to_owned(),
        }
    }

    #[cfg(test)]
    pub fn for_tests(os_name: &str, os_arch: &str) -> Self {
        Self {
            os_name: os_name.to_owned(),
            os_arch: os_arch.to_owned(),
            os_version: String::new(),
            features: HashMap::new(),
        }
    }
}

/// Mojang OS name for the current platform.
pub fn os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "osx",
        other => other,
    }
}

/// Evaluates a Mojang `rules` list. Missing or empty rules allow everything;
/// otherwise the last matching rule wins (starting from "disallowed").
pub fn rules_allow(rules: Option<&[Rule]>, env: &Environment) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }

    let mut allowed = false;
    for rule in rules {
        if rule_matches(rule, env) {
            allowed = matches!(rule.action, RuleAction::Allow);
        }
    }
    allowed
}

fn rule_matches(rule: &Rule, env: &Environment) -> bool {
    if let Some(os) = &rule.os {
        if let Some(name) = &os.name {
            if name != &env.os_name {
                return false;
            }
        }
        if let Some(arch) = &os.arch {
            // Mirror the JVM `os.arch` values Mojang rules are written against:
            // 64-bit x86 is "amd64" on Windows/Linux but "x86_64" on macOS,
            // so the classic `{"arch":"x86"}` regex matches only 32-bit x86
            // (and macOS x86_64), exactly like the official launcher.
            let candidates: &[&str] = match (env.os_arch.as_str(), env.os_name.as_str()) {
                ("x86_64", "osx") => &["x86_64"],
                ("x86_64", _) => &["amd64", "x64"],
                ("x86", _) => &["x86", "i386", "i686"],
                ("aarch64", _) => &["aarch64", "arm64"],
                ("arm", _) => &["arm", "armv7"],
                _ => &[],
            };
            let matches_arch = if candidates.is_empty() {
                regex_matches(arch, &env.os_arch)
            } else {
                candidates
                    .iter()
                    .any(|candidate| regex_matches(arch, candidate))
            };
            if !matches_arch {
                return false;
            }
        }
        if let Some(version) = &os.version {
            if !regex_matches(version, &env.os_version) {
                return false;
            }
        }
    }

    if let Some(features) = &rule.features {
        for (feature, expected) in features {
            let actual = env.features.get(feature).copied().unwrap_or(false);
            if actual != *expected {
                return false;
            }
        }
    }

    true
}

fn regex_matches(pattern: &str, value: &str) -> bool {
    Regex::new(pattern)
        .map(|regex| regex.is_match(value))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(json: &str) -> Rule {
        serde_json::from_str(json).expect("valid rule")
    }

    #[test]
    fn missing_or_empty_rules_allow_everything() {
        let env = Environment::for_tests("linux", "x86_64");
        assert!(rules_allow(None, &env));
        assert!(rules_allow(Some(&[]), &env));
    }

    #[test]
    fn os_name_rules_select_the_right_platform() {
        let rules = vec![rule(r#"{"action":"allow","os":{"name":"windows"}}"#)];
        assert!(rules_allow(
            Some(&rules),
            &Environment::for_tests("windows", "x86_64")
        ));
        assert!(!rules_allow(
            Some(&rules),
            &Environment::for_tests("linux", "x86_64")
        ));
        assert!(!rules_allow(
            Some(&rules),
            &Environment::for_tests("osx", "aarch64")
        ));
    }

    #[test]
    fn last_matching_rule_wins() {
        // Typical old lwjgl rule: allow everywhere, disallow a specific macOS version.
        let mut env = Environment::for_tests("osx", "x86_64");
        env.os_version = "10.5.8".to_owned();
        let rules = vec![
            rule(r#"{"action":"allow"}"#),
            rule(r#"{"action":"disallow","os":{"name":"osx","version":"^10\\.5\\.\\d$"}}"#),
        ];
        assert!(!rules_allow(Some(&rules), &env));

        env.os_version = "14.4".to_owned();
        assert!(rules_allow(Some(&rules), &env));
    }

    #[test]
    fn feature_rules_are_false_unless_enabled() {
        let rules = vec![rule(
            r#"{"action":"allow","features":{"is_demo_user":true}}"#,
        )];
        let mut env = Environment::for_tests("windows", "x86_64");
        assert!(!rules_allow(Some(&rules), &env));
        env.features.insert("is_demo_user".into(), true);
        assert!(rules_allow(Some(&rules), &env));
    }

    #[test]
    fn arch_rules_match_aliases() {
        let rules = vec![rule(r#"{"action":"allow","os":{"arch":"x86"}}"#)];
        // 32-bit x86 matches, 64-bit does not (keeps -Xss1M off amd64 like Mojang's launcher).
        assert!(rules_allow(
            Some(&rules),
            &Environment::for_tests("windows", "x86")
        ));
        assert!(!rules_allow(
            Some(&rules),
            &Environment::for_tests("windows", "x86_64")
        ));

        let arm = vec![rule(r#"{"action":"allow","os":{"arch":"arm64"}}"#)];
        assert!(rules_allow(
            Some(&arm),
            &Environment::for_tests("osx", "aarch64")
        ));
        assert!(rules_allow(
            Some(&arm),
            &Environment::for_tests("windows", "aarch64")
        ));
        assert!(!rules_allow(
            Some(&arm),
            &Environment::for_tests("windows", "x86_64")
        ));
    }

    #[test]
    fn native_classifiers_follow_platform() {
        assert_eq!(
            Environment::for_tests("windows", "x86_64").native_classifier(),
            "natives-windows"
        );
        assert_eq!(
            Environment::for_tests("windows", "aarch64").native_classifier(),
            "natives-windows-arm64"
        );
        assert_eq!(
            Environment::for_tests("windows", "x86").native_classifier(),
            "natives-windows-x86"
        );
        assert_eq!(
            Environment::for_tests("osx", "aarch64").native_classifier(),
            "natives-macos-arm64"
        );
        assert_eq!(
            Environment::for_tests("osx", "x86_64").native_classifier(),
            "natives-macos"
        );
        assert_eq!(
            Environment::for_tests("linux", "x86_64").native_classifier(),
            "natives-linux"
        );
    }

    #[test]
    fn arch_bits_distinguishes_32_and_64_bit() {
        assert_eq!(Environment::for_tests("windows", "x86").arch_bits(), "32");
        assert_eq!(
            Environment::for_tests("windows", "x86_64").arch_bits(),
            "64"
        );
    }
}
