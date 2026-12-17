//! Harness-specific always-on rule file frontmatter projections.

/// Always-on rule file projection targets supported by Tether.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleProjectionTarget {
    Antigravity,
    Cursor,
    Kiro,
    Copilot,
    Plain,
}

impl RuleProjectionTarget {
    /// Returns the default repo-relative projection path from `specs/harness-matrix.md`.
    #[must_use]
    pub const fn default_relative_path(self) -> &'static str {
        match self {
            Self::Antigravity => ".agents/rules/tether-head.md",
            Self::Cursor => ".cursor/rules/tether-head.mdc",
            Self::Kiro => ".kiro/steering/tether-head.md",
            Self::Copilot => ".github/instructions/tether-head.instructions.md",
            Self::Plain => ".tether/HEAD.md",
        }
    }

    const fn frontmatter(self) -> Option<&'static str> {
        match self {
            Self::Antigravity => Some("---\ntrigger: always_on\n---\n\n"),
            Self::Cursor => Some(
                "---\ndescription: Tether compiled project context\nalwaysApply: true\n---\n\n",
            ),
            Self::Kiro => Some("---\ninclusion: always\n---\n\n"),
            Self::Copilot => Some("---\napplyTo: \"**\"\n---\n\n"),
            Self::Plain => None,
        }
    }
}

/// Formats `head_md` for a harness-specific always-on rule target by prepending
/// valid YAML frontmatter without mutating the core `HEAD.md` body.
#[must_use]
pub fn render_rule_projection(head_md: &str, target: RuleProjectionTarget) -> String {
    match target.frontmatter() {
        Some(prefix) => {
            let mut out = String::with_capacity(prefix.len() + head_md.len());
            out.push_str(prefix);
            out.push_str(head_md);
            out
        }
        None => head_md.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_rule_projection_prepends_frontmatter_without_mutating_body() {
        let body = "# Tether HEAD\n\n## Workspace\n- Repo: tether\n";
        let cases = [
            (
                RuleProjectionTarget::Antigravity,
                "---\ntrigger: always_on\n---\n\n",
                ".agents/rules/tether-head.md",
            ),
            (
                RuleProjectionTarget::Cursor,
                "---\ndescription: Tether compiled project context\nalwaysApply: true\n---\n\n",
                ".cursor/rules/tether-head.mdc",
            ),
            (
                RuleProjectionTarget::Kiro,
                "---\ninclusion: always\n---\n\n",
                ".kiro/steering/tether-head.md",
            ),
            (
                RuleProjectionTarget::Copilot,
                "---\napplyTo: \"**\"\n---\n\n",
                ".github/instructions/tether-head.instructions.md",
            ),
            (RuleProjectionTarget::Plain, "", ".tether/HEAD.md"),
        ];

        for (target, expected_prefix, expected_path) in cases {
            assert_eq!(target.default_relative_path(), expected_path);
            let rendered = render_rule_projection(body, target);
            assert!(
                rendered.starts_with(expected_prefix),
                "target={target:?} missing expected prefix"
            );
            assert_eq!(
                &rendered[expected_prefix.len()..],
                body,
                "target={target:?} mutated HEAD.md body"
            );
        }
    }
}
