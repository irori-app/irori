//! Pre-compiled typed data-binding expressions and reactive local scene state.
//!
//! Expressions are parsed once when a pack is loaded and evaluated directly
//! against typed host snapshots (`EvalContext`) with zero regexes, zero
//! dynamic eval, and zero allocations on boolean checks.

use std::collections::BTreeMap;

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Maximum number of tokens accepted in a single expression string.
pub const MAX_EXPR_TOKENS: usize = 64;
/// Maximum AST nesting depth accepted in a single expression.
pub const MAX_EXPR_DEPTH: usize = 12;
/// Maximum number of local state keys per scene (`scene.state`).
pub const MAX_STATE_KEYS: usize = 16;
/// Maximum enum variants allowed for a single `StateDecl::Enum`.
pub const MAX_ENUM_VARIANTS: usize = 16;

/// Declarative definition for one key in `scene.state`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum StateDecl {
    Bool {
        default: bool,
    },
    Enum {
        default: String,
        variants: Vec<String>,
    },
}

impl StateDecl {
    pub fn validate(&self, key: &str) -> Result<()> {
        ensure!(
            irori_addon_options::identifier(key),
            "scene.state key `{key}` must be a valid identifier"
        );
        match self {
            Self::Bool { .. } => Ok(()),
            Self::Enum { default, variants } => {
                ensure!(
                    (2..=MAX_ENUM_VARIANTS).contains(&variants.len()),
                    "scene.state.{key}: enum must declare 2..={MAX_ENUM_VARIANTS} variants"
                );
                for v in variants {
                    ensure!(
                        irori_addon_options::identifier(v),
                        "scene.state.{key}: invalid variant `{v}`"
                    );
                }
                ensure!(
                    variants.iter().any(|v| v == default),
                    "scene.state.{key}: default `{default}` must be listed in variants"
                );
                Ok(())
            }
        }
    }

    pub fn initial_value(&self) -> StateValue {
        match self {
            Self::Bool { default } => StateValue::Bool(*default),
            Self::Enum { default, .. } => StateValue::Enum(default.clone()),
        }
    }

    pub fn accepts(&self, value: &StateValue) -> bool {
        match (self, value) {
            (Self::Bool { .. }, StateValue::Bool(_)) => true,
            (Self::Enum { variants, .. }, StateValue::Enum(v)) => variants.iter().any(|x| x == v),
            _ => false,
        }
    }
}

/// Live value held in a scene's reactive local state map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StateValue {
    Bool(bool),
    Enum(String),
}

/// Native action triggered by a scene button or shortcut to mutate `scene.state`
/// or open a protected shell surface without calling any extension RPC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum StateAction {
    SetState { key: String, value: StateValue },
    ToggleState { key: String },
    ToggleAllGames,
    OpenSearch,
    OpenAppearance,
}

/// Runtime container for a scene's local state (`scene.state`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SceneState {
    values: BTreeMap<String, StateValue>,
}

impl SceneState {
    pub fn from_decls(decls: &BTreeMap<String, StateDecl>) -> Self {
        let values = decls
            .iter()
            .map(|(k, d)| (k.clone(), d.initial_value()))
            .collect();
        Self { values }
    }

    pub fn get(&self, key: &str) -> Option<&StateValue> {
        self.values.get(key)
    }

    pub fn apply(&mut self, decls: &BTreeMap<String, StateDecl>, action: &StateAction) -> bool {
        match action {
            StateAction::SetState { key, value } => {
                let Some(decl) = decls.get(key) else {
                    return false;
                };
                if !decl.accepts(value) {
                    return false;
                }
                if self.values.get(key) == Some(value) {
                    return false;
                }
                self.values.insert(key.clone(), value.clone());
                true
            }
            StateAction::ToggleState { key } => {
                let Some(decl) = decls.get(key) else {
                    return false;
                };
                match decl {
                    StateDecl::Bool { default } => {
                        let cur = match self.values.get(key) {
                            Some(StateValue::Bool(b)) => *b,
                            _ => *default,
                        };
                        self.values.insert(key.clone(), StateValue::Bool(!cur));
                        true
                    }
                    StateDecl::Enum { variants, default } => {
                        let cur = match self.values.get(key) {
                            Some(StateValue::Enum(s)) => s.as_str(),
                            _ => default.as_str(),
                        };
                        let idx = variants.iter().position(|v| v == cur).unwrap_or(0);
                        let next_idx = (idx + 1) % variants.len().max(1);
                        if let Some(next_val) = variants.get(next_idx) {
                            self.values
                                .insert(key.clone(), StateValue::Enum(next_val.clone()));
                            true
                        } else {
                            false
                        }
                    }
                }
            }
            StateAction::ToggleAllGames | StateAction::OpenSearch | StateAction::OpenAppearance => {
                false
            }
        }
    }
}

// The host snapshot and the closed set of accepted paths must agree.
// Runtime access remains typed and exhaustively matched in EvalContext.
macro_rules! bindings {
    ($($group:ident: $snapshot:ident<$life:lifetime> {
        $($field:ident: $ty:ty => $variant:ident,)+
    })+) => {
        $(
            #[derive(Clone, Debug, Default)]
            pub struct $snapshot<$life> {
                $(pub $field: $ty,)+
            }
        )+

        /// Typed field reference in a pre-compiled data-binding expression.
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum FieldRef {
            $($($variant,)+)+
            Option(String),
            State(String),
            ExtData { ext_id: String, key: String },
        }

        impl FieldRef {
            fn host_field(path: &str) -> Result<Self> {
                match path {
                    $($(concat!(stringify!($group), ".", stringify!($field)) => Ok(Self::$variant),)+)+
                    _ => bail!("unknown data-binding path `{path}`"),
                }
            }
        }
    };
}

bindings! {
    game: GameBinding<'a> {
        title: &'a str => GameTitle,
        sort_title: &'a str => GameSortTitle,
        runner: &'a str => GameRunner,
        platform: &'a str => GamePlatform,
        developer: &'a str => GameDeveloper,
        publisher: &'a str => GamePublisher,
        release_year: Option<i32> => GameReleaseYear,
        genres: &'a [String] => GameGenres,
        tags: &'a [String] => GameTags,
        playtime_mins: u64 => GamePlaytimeMins,
        last_played_days: Option<u32> => GameLastPlayedDays,
        is_installed: bool => GameIsInstalled,
        is_favourite: bool => GameIsFavourite,
        is_running: bool => GameIsRunning,
        critic_score: Option<u8> => GameCriticScore,
        achievements_pct: Option<u8> => GameAchievementsPct,
        has_cover: bool => GameHasCover,
        has_hero: bool => GameHasHero,
        has_logo: bool => GameHasLogo,
        has_icon: bool => GameHasIcon,
        has_video: bool => GameHasVideo,
    }
    library: LibraryBinding<'a> {
        total_count: usize => LibraryTotalCount,
        filtered_count: usize => LibraryFilteredCount,
        installed_count: usize => LibraryInstalledCount,
        active_filter: &'a str => LibraryActiveFilter,
    }
    session: SessionBinding<'a> {
        clock_hm: &'a str => SessionClockHm,
        active_downloads: usize => SessionActiveDownloads,
        controller_connected: bool => SessionControllerConnected,
    }
}

impl FieldRef {
    pub fn parse(path: &str) -> Result<Self> {
        if let Some(key) = path.strip_prefix("options.") {
            ensure!(
                irori_addon_options::identifier(key),
                "invalid option key `{key}` in expression"
            );
            return Ok(Self::Option(key.to_owned()));
        }
        if let Some(key) = path.strip_prefix("state.") {
            ensure!(
                irori_addon_options::identifier(key),
                "invalid state key `{key}` in expression"
            );
            return Ok(Self::State(key.to_owned()));
        }
        if let Some(rest) = path.strip_prefix("ext.") {
            let Some((ext_id, key)) = rest.rsplit_once('.') else {
                bail!("ext binding `{path}` must have format `ext.<ext_id>.<key>`");
            };
            ensure!(
                is_valid_ext_id(ext_id),
                "invalid extension id `{ext_id}` in expression"
            );
            ensure!(
                irori_addon_options::identifier(key),
                "invalid extension data key `{key}` in expression"
            );
            return Ok(Self::ExtData {
                ext_id: ext_id.to_owned(),
                key: key.to_owned(),
            });
        }
        Self::host_field(path)
    }
}

fn is_valid_ext_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && !id.ends_with('.')
        && !id.contains("..")
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        })
}

/// Nested map of published extension data (`ext_id -> key -> scalar/status JSON`).
/// Two-level `BTreeMap` allows zero-allocation lookups via `(&str, &str)`.
pub type ExtDataMap = BTreeMap<String, BTreeMap<String, Value>>;

/// Scalar or list value produced when evaluating an expression.
#[derive(Clone, Debug, PartialEq)]
pub enum BoundValue<'a> {
    Bool(bool),
    Number(f64),
    Str(&'a str),
    StrList(&'a [String]),
    Null,
}

impl BoundValue<'_> {
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Number(n) => *n != 0.0 && !n.is_nan(),
            Self::Str(s) => !s.is_empty(),
            Self::StrList(list) => !list.is_empty(),
            Self::Null => false,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }

    pub fn format_with(&self, fmt: Option<&str>) -> String {
        match (self, fmt) {
            (Self::Null, _) => String::new(),
            (Self::Bool(b), _) => b.to_string(),
            (Self::Str(s), _) => (*s).to_owned(),
            (Self::StrList(list), _) => list.join(", "),
            (Self::Number(n), Some("percent")) if n.is_finite() => format!("{}%", n.round() as i64),
            (Self::Number(n), Some("hours")) if n.is_finite() => format!("{:.1}h", n / 60.0),
            (Self::Number(n), Some("number") | None) if n.is_finite() => {
                if (n.fract()).abs() < 1e-6 {
                    format!("{}", *n as i64)
                } else {
                    format!("{n:.1}")
                }
            }
            (Self::Number(_), _) => String::new(),
        }
    }
}

/// Expand `{path}` and `{path|fmt}` placeholders in a single pass with zero
/// recursion. Missing or invalid paths produce an empty string.
pub fn expand_template(template: &str, ctx: &EvalContext<'_>) -> String {
    const MAX_OUT: usize = 4096;
    if !template.contains('{') {
        return template.chars().take(MAX_OUT).collect();
    }
    let mut out = String::with_capacity(template.len().min(MAX_OUT));
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(prefix) = rest.get(..open) else {
            break;
        };
        out.push_str(prefix);
        let Some(after_open) = rest.get(open + 1..) else {
            break;
        };
        let Some(close) = after_open.find('}') else {
            out.push('{');
            out.push_str(after_open);
            rest = "";
            break;
        };
        let token = after_open.get(..close).unwrap_or_default().trim();
        let (path, fmt) = match token.split_once('|') {
            Some((p, f)) => (p.trim(), Some(f.trim())),
            None => (token, None),
        };
        if let Ok(field) = FieldRef::parse(path) {
            out.push_str(&ctx.resolve(&field).format_with(fmt));
        }
        rest = after_open.get(close + 1..).unwrap_or_default();
        if out.len() >= MAX_OUT {
            break;
        }
    }
    out.push_str(rest);
    if out.chars().count() > MAX_OUT {
        out.chars().take(MAX_OUT).collect()
    } else {
        out
    }
}

/// Typed host snapshot for evaluating `Expr` against the currently selected
/// game, library summary, live session, author options, local `scene.state`,
/// and published extension data (`ext.<id>.<key>`).
#[derive(Clone, Debug, Default)]
pub struct EvalContext<'a> {
    pub game: Option<&'a GameBinding<'a>>,
    pub library: LibraryBinding<'a>,
    pub session: SessionBinding<'a>,
    pub options: Option<&'a BTreeMap<String, Value>>,
    pub state: Option<&'a SceneState>,
    pub ext_data: Option<&'a ExtDataMap>,
}

impl<'a> EvalContext<'a> {
    pub fn resolve(&'a self, field: &FieldRef) -> BoundValue<'a> {
        use BoundValue::{Bool, Null, Number, Str, StrList};
        use FieldRef::*;
        let game = self.game;
        match field {
            GameTitle => game.map_or(Null, |g| Str(g.title)),
            GameSortTitle => game.map_or(Null, |g| Str(g.sort_title)),
            GameRunner => game.map_or(Null, |g| Str(g.runner)),
            GamePlatform => game.map_or(Null, |g| Str(g.platform)),
            GameDeveloper => game.map_or(Null, |g| Str(g.developer)),
            GamePublisher => game.map_or(Null, |g| Str(g.publisher)),
            GameReleaseYear => game
                .and_then(|g| g.release_year)
                .map_or(Null, |v| Number(f64::from(v))),
            GameGenres => game.map_or(Null, |g| StrList(g.genres)),
            GameTags => game.map_or(Null, |g| StrList(g.tags)),
            GamePlaytimeMins => game.map_or(Null, |g| Number(g.playtime_mins as f64)),
            GameLastPlayedDays => game
                .and_then(|g| g.last_played_days)
                .map_or(Null, |v| Number(f64::from(v))),
            GameIsInstalled => Bool(game.is_some_and(|g| g.is_installed)),
            GameIsFavourite => Bool(game.is_some_and(|g| g.is_favourite)),
            GameIsRunning => Bool(game.is_some_and(|g| g.is_running)),
            GameCriticScore => game
                .and_then(|g| g.critic_score)
                .map_or(Null, |v| Number(f64::from(v))),
            GameAchievementsPct => game
                .and_then(|g| g.achievements_pct)
                .map_or(Null, |v| Number(f64::from(v))),
            GameHasCover => Bool(game.is_some_and(|g| g.has_cover)),
            GameHasHero => Bool(game.is_some_and(|g| g.has_hero)),
            GameHasLogo => Bool(game.is_some_and(|g| g.has_logo)),
            GameHasIcon => Bool(game.is_some_and(|g| g.has_icon)),
            GameHasVideo => Bool(game.is_some_and(|g| g.has_video)),
            LibraryTotalCount => Number(self.library.total_count as f64),
            LibraryFilteredCount => Number(self.library.filtered_count as f64),
            LibraryInstalledCount => Number(self.library.installed_count as f64),
            LibraryActiveFilter => Str(self.library.active_filter),
            SessionClockHm => Str(self.session.clock_hm),
            SessionActiveDownloads => Number(self.session.active_downloads as f64),
            SessionControllerConnected => Bool(self.session.controller_connected),
            Option(key) => match self.options.and_then(|m| m.get(key)) {
                Some(Value::Bool(b)) => Bool(*b),
                Some(Value::Number(n)) => n.as_f64().map_or(Null, Number),
                Some(Value::String(s)) => Str(s.as_str()),
                _ => Null,
            },
            State(key) => match self.state.and_then(|s| s.get(key)) {
                Some(StateValue::Bool(b)) => Bool(*b),
                Some(StateValue::Enum(s)) => Str(s.as_str()),
                None => Null,
            },
            ExtData { ext_id, key } => match self
                .ext_data
                .and_then(|exts| exts.get(ext_id.as_str()))
                .and_then(|keys| keys.get(key.as_str()))
            {
                Some(Value::Bool(b)) => Bool(*b),
                Some(Value::Number(n)) => n.as_f64().map_or(Null, Number),
                Some(Value::String(s)) => Str(s.as_str()),
                Some(Value::Object(obj)) => obj
                    .get("label")
                    .or_else(|| obj.get("value"))
                    .or_else(|| obj.get("id"))
                    .and_then(Value::as_str)
                    .map_or(Null, Str),
                _ => Null,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Literal {
    Bool(bool),
    Number(f64),
    Str(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
}

/// Pre-compiled expression AST (zero string parsing or regexes at runtime).
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Field(FieldRef),
    Lit(Literal),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Cmp(CmpOp, Box<Expr>, Box<Expr>),
}

impl Expr {
    pub fn parse(input: &str) -> Result<Self> {
        let tokens = tokenize(input)?;
        ensure!(!tokens.is_empty(), "empty data-binding expression");
        let mut parser = Parser {
            tokens: tokens.into_iter().peekable(),
            depth: 0,
        };
        let expr = parser.parse_or()?;
        ensure!(
            parser.tokens.peek().is_none(),
            "unexpected trailing token in expression `{input}`"
        );
        Ok(expr)
    }

    pub fn eval_bool(&self, ctx: &EvalContext<'_>) -> bool {
        self.eval(ctx).is_truthy()
    }

    pub fn eval<'a>(&'a self, ctx: &'a EvalContext<'a>) -> BoundValue<'a> {
        match self {
            Self::Field(f) => ctx.resolve(f),
            Self::Lit(Literal::Bool(b)) => BoundValue::Bool(*b),
            Self::Lit(Literal::Number(n)) => BoundValue::Number(*n),
            Self::Lit(Literal::Str(s)) => BoundValue::Str(s.as_str()),
            Self::Not(inner) => BoundValue::Bool(!inner.eval_bool(ctx)),
            Self::And(a, b) => BoundValue::Bool(a.eval_bool(ctx) && b.eval_bool(ctx)),
            Self::Or(a, b) => BoundValue::Bool(a.eval_bool(ctx) || b.eval_bool(ctx)),
            Self::Cmp(op, lhs, rhs) => {
                let l = lhs.eval(ctx);
                let r = rhs.eval(ctx);
                BoundValue::Bool(compare(*op, &l, &r))
            }
        }
    }
}

fn compare(op: CmpOp, l: &BoundValue<'_>, r: &BoundValue<'_>) -> bool {
    match op {
        CmpOp::Eq => values_eq(l, r),
        CmpOp::Ne => !values_eq(l, r),
        CmpOp::Lt => numeric_cmp(l, r, |a, b| a < b),
        CmpOp::Le => numeric_cmp(l, r, |a, b| a <= b),
        CmpOp::Gt => numeric_cmp(l, r, |a, b| a > b),
        CmpOp::Ge => numeric_cmp(l, r, |a, b| a >= b),
        CmpOp::In => match (l, r) {
            (BoundValue::Str(needle), BoundValue::StrList(haystack)) => haystack
                .iter()
                .any(|item| item.eq_ignore_ascii_case(needle)),
            (BoundValue::Str(needle), BoundValue::Str(haystack)) => haystack.contains(needle),
            _ => false,
        },
    }
}

fn values_eq(l: &BoundValue<'_>, r: &BoundValue<'_>) -> bool {
    match (l, r) {
        (BoundValue::Bool(a), BoundValue::Bool(b)) => a == b,
        (BoundValue::Number(a), BoundValue::Number(b)) => (a - b).abs() < f64::EPSILON,
        (BoundValue::Str(a), BoundValue::Str(b)) => a == b,
        (BoundValue::Null, BoundValue::Null) => true,
        _ => false,
    }
}

fn numeric_cmp(l: &BoundValue<'_>, r: &BoundValue<'_>, f: impl FnOnce(f64, f64) -> bool) -> bool {
    match (l, r) {
        (BoundValue::Number(a), BoundValue::Number(b)) => f(*a, *b),
        _ => false,
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Ident(String),
    Str(String),
    Num(f64),
    Bool(bool),
    And,
    Or,
    Not,
    Compare(CmpOp),
    LParen,
    RParen,
}

fn tokenize(input: &str) -> Result<Vec<Token>> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            continue;
        }
        ensure!(
            out.len() < MAX_EXPR_TOKENS,
            "expression exceeds {MAX_EXPR_TOKENS} tokens"
        );
        let token = match ch {
            '(' => Token::LParen,
            ')' => Token::RParen,
            '!' if chars.next_if_eq(&'=').is_some() => Token::Compare(CmpOp::Ne),
            '!' => Token::Not,
            '<' if chars.next_if_eq(&'=').is_some() => Token::Compare(CmpOp::Le),
            '<' => Token::Compare(CmpOp::Lt),
            '>' if chars.next_if_eq(&'=').is_some() => Token::Compare(CmpOp::Ge),
            '>' => Token::Compare(CmpOp::Gt),
            '=' | '&' | '|' => {
                ensure!(
                    chars.next_if_eq(&ch).is_some(),
                    "expected `{ch}{ch}` in expression"
                );
                match ch {
                    '=' => Token::Compare(CmpOp::Eq),
                    '&' => Token::And,
                    _ => Token::Or,
                }
            }
            '\'' | '"' => {
                let mut buf = String::new();
                loop {
                    match chars.next() {
                        Some(c) if c == ch => break,
                        Some('\\') => buf.push(chars.next().ok_or_else(|| {
                            anyhow::anyhow!("unterminated escape in expression string")
                        })?),
                        Some(c) => buf.push(c),
                        None => bail!("unterminated string literal in expression"),
                    }
                }
                Token::Str(buf)
            }
            c if c.is_ascii_digit()
                || (c == '-' && chars.peek().is_some_and(char::is_ascii_digit)) =>
            {
                let mut buf = String::from(c);
                while let Some(d) = chars.next_if(char::is_ascii_digit) {
                    buf.push(d);
                }
                if chars.next_if_eq(&'.').is_some() {
                    buf.push('.');
                    while let Some(d) = chars.next_if(char::is_ascii_digit) {
                        buf.push(d);
                    }
                }
                let n: f64 = buf
                    .parse()
                    .map_err(|_| anyhow::anyhow!("invalid number `{buf}` in expression"))?;
                ensure!(n.is_finite(), "non-finite number in expression");
                Token::Num(n)
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut buf = String::from(c);
                while let Some(d) =
                    chars.next_if(|&d| d.is_ascii_alphanumeric() || matches!(d, '_' | '.' | '-'))
                {
                    buf.push(d);
                }
                match buf.as_str() {
                    "true" => Token::Bool(true),
                    "false" => Token::Bool(false),
                    "in" => Token::Compare(CmpOp::In),
                    _ => Token::Ident(buf),
                }
            }
            other => bail!("unexpected character `{other}` in expression"),
        };
        out.push(token);
    }
    Ok(out)
}

struct Parser {
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
    depth: usize,
}

impl Parser {
    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        ensure!(
            self.depth <= MAX_EXPR_DEPTH,
            "expression exceeds maximum nesting depth of {MAX_EXPR_DEPTH}"
        );
        Ok(())
    }

    fn parse_or(&mut self) -> Result<Expr> {
        self.enter()?;
        let mut lhs = self.parse_and()?;
        while self.tokens.next_if_eq(&Token::Or).is_some() {
            let rhs = self.parse_and()?;
            lhs = Expr::Or(Box::new(lhs), Box::new(rhs));
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr> {
        self.enter()?;
        let mut lhs = self.parse_cmp()?;
        while self.tokens.next_if_eq(&Token::And).is_some() {
            let rhs = self.parse_cmp()?;
            lhs = Expr::And(Box::new(lhs), Box::new(rhs));
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<Expr> {
        self.enter()?;
        let lhs = self.parse_unary()?;
        let out = if let Some(Token::Compare(op)) = self.tokens.peek() {
            let op = *op;
            self.tokens.next();
            let rhs = self.parse_unary()?;
            Expr::Cmp(op, Box::new(lhs), Box::new(rhs))
        } else {
            lhs
        };
        self.depth -= 1;
        Ok(out)
    }

    fn parse_unary(&mut self) -> Result<Expr> {
        self.enter()?;
        let out = if self.tokens.next_if_eq(&Token::Not).is_some() {
            Expr::Not(Box::new(self.parse_unary()?))
        } else {
            self.parse_primary()?
        };
        self.depth -= 1;
        Ok(out)
    }

    fn parse_primary(&mut self) -> Result<Expr> {
        match self.tokens.next() {
            Some(Token::Bool(b)) => Ok(Expr::Lit(Literal::Bool(b))),
            Some(Token::Num(n)) => Ok(Expr::Lit(Literal::Number(n))),
            Some(Token::Str(s)) => Ok(Expr::Lit(Literal::Str(s))),
            Some(Token::Ident(path)) => Ok(Expr::Field(FieldRef::parse(&path)?)),
            Some(Token::LParen) => {
                let inner = self.parse_or()?;
                ensure!(
                    matches!(self.tokens.next(), Some(Token::RParen)),
                    "missing closing `)` in expression"
                );
                Ok(inner)
            }
            Some(Token::Compare(op)) => bail!("unexpected token `Some({op:?})` in expression"),
            other => bail!("unexpected token `{other:?}` in expression"),
        }
    }
}
