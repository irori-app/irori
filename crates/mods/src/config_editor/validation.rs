//! Validate structured files before touching either the file or its backup.
use super::{ConfigFormat, Result, Value, json_store};
use anyhow::Context as _;

/// Location in the edited text, without copying its contents into an error.
#[derive(Debug)]
pub struct TomlLocation {
    pub line: usize,
    pub column: usize,
}

impl std::fmt::Display for TomlLocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invalid TOML at {}:{}", self.line, self.column)
    }
}

impl std::error::Error for TomlLocation {}

pub(super) fn validate(format: ConfigFormat, raw: &str) -> Result<()> {
    match format {
        ConfigFormat::Json => {
            let _: Value =
                json_store::from_str(raw).context("JSON syntax error in raw config text")?;
        }
        ConfigFormat::Toml => {
            raw.parse::<toml::Table>().map_err(|error| {
                let prefix = error
                    .span()
                    .and_then(|s| raw.get(..s.start))
                    .unwrap_or_default();
                let last = prefix
                    .rsplit_once('\n')
                    .map_or(prefix, |(_, suffix)| suffix);
                TomlLocation {
                    line: prefix.matches('\n').count() + 1,
                    column: last.chars().count() + 1,
                }
            })?;
        }
        ConfigFormat::Ini | ConfigFormat::Cfg => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn errors_are_located_without_echoing_the_document() {
        let error = validate(ConfigFormat::Toml, "# private\nvalue = ]").unwrap_err();
        let location = error.downcast_ref::<TomlLocation>().unwrap();
        assert_eq!((location.line, location.column), (2, 9));
        assert!(!format!("{error:?}").contains("private"));
    }
}
