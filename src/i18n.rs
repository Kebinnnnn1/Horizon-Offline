//! Centralized localization layer (`tr` / `trf`) modeled after Horizon's launcher i18n.
//! Every user-facing label, heading, tooltip, and status message routes through here so
//! translations can be plugged in without touching view code.

/// Returns the localized string for `key` (currently English source strings).
#[inline]
pub fn tr(key: &str) -> &str {
    key
}

/// Formats a localized template by substituting `{name}` placeholders.
pub fn trf(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = tr(template).to_owned();
    for (k, v) in args {
        let needle = format!("{{{k}}}");
        out = out.replace(&needle, v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tr_and_trf_substitute_placeholders() {
        assert_eq!(tr("Play"), "Play");
        assert_eq!(
            trf("Installed {name} v{ver}", &[("name", "Zoom"), ("ver", "3.0.3")]),
            "Installed Zoom v3.0.3"
        );
    }
}
