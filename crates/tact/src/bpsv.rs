// SPDX-License-Identifier: GPL-3.0-or-later
//! BPSV ("Blizzard pipe-separated values") table parser.
//!
//! Ribbit version responses and local `.build.info` files share this text
//! format: a header line of `Name!TYPE:width` columns separated by `|`,
//! optional `#` comment lines (such as `## seqn = N`), and one row per line.

use crate::{Error, Result};

/// A column declaration parsed from a BPSV header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// Declared type, upper-cased (`STRING`, `HEX`, `DEC`).
    pub kind: String,
    pub width: u32,
}

/// A parsed BPSV table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    columns: Vec<Column>,
    rows: Vec<Vec<String>>,
    seqn: Option<u64>,
}

/// A borrowed row inside a [`Table`].
#[derive(Debug, Clone, Copy)]
pub struct Row<'a> {
    table: &'a Table,
    values: &'a [String],
}

impl Table {
    /// Parses a BPSV table from text.
    pub fn parse(text: &str) -> Result<Self> {
        let mut columns: Option<Vec<Column>> = None;
        let mut rows = Vec::new();
        let mut seqn = None;

        for (index, raw) in text.lines().enumerate() {
            let line = raw.trim_end_matches('\r');
            if line.trim().is_empty() {
                continue;
            }
            if let Some(comment) = line.strip_prefix('#') {
                if let Some(value) = parse_seqn(comment) {
                    seqn = Some(value);
                }
                continue;
            }
            match &columns {
                None => columns = Some(parse_header(line)?),
                Some(cols) => {
                    let values: Vec<String> = line.split('|').map(str::to_owned).collect();
                    if values.len() != cols.len() {
                        return Err(Error::format(
                            "BPSV table",
                            format!(
                                "line {} has {} fields, header declares {}",
                                index + 1,
                                values.len(),
                                cols.len()
                            ),
                        ));
                    }
                    rows.push(values);
                }
            }
        }

        let columns = columns.ok_or_else(|| Error::format("BPSV table", "missing header line"))?;
        Ok(Self {
            columns,
            rows,
            seqn,
        })
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn seqn(&self) -> Option<u64> {
        self.seqn
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn rows(&self) -> impl Iterator<Item = Row<'_>> {
        self.rows.iter().map(|values| Row {
            table: self,
            values,
        })
    }

    fn column_index(&self, name: &str) -> Option<usize> {
        self.columns
            .iter()
            .position(|column| column.name.eq_ignore_ascii_case(name))
    }
}

impl<'a> Row<'a> {
    /// Returns the cell value of `column` (matched ASCII case-insensitively).
    pub fn get(&self, column: &str) -> Option<&'a str> {
        let index = self.table.column_index(column)?;
        self.values.get(index).map(String::as_str)
    }

    /// Like [`Row::get`], treating an empty cell as absent.
    pub fn get_non_empty(&self, column: &str) -> Option<&'a str> {
        self.get(column).filter(|value| !value.is_empty())
    }

    /// Like [`Row::get`], returning a format error if the column is missing.
    pub fn require(&self, column: &str, what: &'static str) -> Result<&'a str> {
        self.get(column)
            .ok_or_else(|| Error::format(what, format!("missing column `{column}`")))
    }

    /// Returns all cell values in header column order.
    pub fn values(&self) -> &'a [String] {
        self.values
    }
}

fn parse_header(line: &str) -> Result<Vec<Column>> {
    line.split('|')
        .map(|field| {
            let (name, spec) = field.split_once('!').ok_or_else(|| {
                Error::format("BPSV header", format!("column `{field}` has no type"))
            })?;
            let (kind, width) = spec.split_once(':').unwrap_or((spec, "0"));
            let width = width.trim().parse().map_err(|_| {
                Error::format("BPSV header", format!("column `{field}` has a bad width"))
            })?;
            if name.is_empty() {
                return Err(Error::format("BPSV header", "empty column name"));
            }
            Ok(Column {
                name: name.to_owned(),
                kind: kind.trim().to_ascii_uppercase(),
                width,
            })
        })
        .collect()
}

fn parse_seqn(comment: &str) -> Option<u64> {
    let rest = comment.trim_start_matches('#').trim();
    let value = rest.strip_prefix("seqn")?.trim_start().strip_prefix('=')?;
    value.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSIONS: &str = "Region!STRING:0|BuildConfig!HEX:16|BuildId!DEC:4|VersionsName!String:0\n\
        ## seqn = 4086085\n\
        us|dd5e630e7a6ad6466075eb1c50e283af|24371|3.0.1.24371\n\
        eu|dd5e630e7a6ad6466075eb1c50e283af|24371|3.0.1.24371\n";

    #[test]
    fn parses_header_rows_and_seqn() {
        let table = Table::parse(VERSIONS).unwrap();
        assert_eq!(table.seqn(), Some(4086085));
        assert_eq!(table.len(), 2);
        assert_eq!(table.columns()[1].kind, "HEX");
        assert_eq!(table.columns()[1].width, 16);
        assert_eq!(table.columns()[3].kind, "STRING");

        let eu = table.rows().nth(1).unwrap();
        assert_eq!(eu.get("Region"), Some("eu"));
        assert_eq!(eu.get("buildid"), Some("24371"));
        assert_eq!(
            eu.require("VersionsName", "versions").unwrap(),
            "3.0.1.24371"
        );
        assert_eq!(eu.get("Nope"), None);
        assert!(eu.require("Nope", "versions").is_err());
    }

    #[test]
    fn handles_crlf_blank_lines_and_empty_values() {
        let text = "A!STRING:0|B!HEX:16\r\n\r\nx|\r\n";
        let table = Table::parse(text).unwrap();
        let row = table.rows().next().unwrap();
        assert_eq!(row.get("A"), Some("x"));
        assert_eq!(row.get("B"), Some(""));
        assert_eq!(row.get_non_empty("B"), None);
        assert_eq!(table.seqn(), None);
    }

    #[test]
    fn rejects_malformed_tables() {
        assert!(Table::parse("A!STRING:0|B!STRING:0\nonly-one\n").is_err());
        assert!(Table::parse("").is_err());
        assert!(Table::parse("## seqn = 3\n").is_err());
        assert!(Table::parse("NoType|B!STRING:0\n").is_err());
        assert!(Table::parse("!STRING:0\n").is_err());
        assert!(Table::parse("A!STRING:notanumber\n").is_err());
    }
}
