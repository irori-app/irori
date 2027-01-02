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

/// Typed field reference in a pre-compiled data-binding expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldRef {
    GameTitle,
    GameSortTitle,
    GameRunner,
    GamePlatform,
    GameDeveloper,
    GamePublisher,
    GameReleaseYear,
    GameGenres,
    GameTags,
    GamePlaytimeMins,
    GameLastPlayedDays,
    GameIsInstalled,
    GameIsFavourite,
    GameIsRunning,
    GameCriticScore,
    GameAchievementsPct,
    GameHasCover,
    GameHasHero,
    GameHasLogo,
    GameHasIcon,
    GameHasVideo,
    LibraryTotalCount,
    LibraryFilteredCount,
    LibraryInstalledCount,
    LibraryActiveFilter,
    SessionClockHm,
    SessionActiveDownloads,
    SessionControllerConnected,
    Option(String),
    State(String),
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
        let field = match path {
            "game.title" => Self::GameTitle,
            "game.sort_title" => Self::GameSortTitle,
            "game.runner" => Self::GameRunner,
            "game.platform" => Self::GamePlatform,
            "game.developer" => Self::GameDeveloper,
            "game.publisher" => Self::GamePublisher,
            "game.release_year" => Self::GameReleaseYear,
            "game.genres" => Self::GameGenres,
            "game.tags" => Self::GameTags,
            "game.playtime_mins" => Self::GamePlaytimeMins,
            "game.last_played_days" => Self::GameLastPlayedDays,
            "game.is_installed" => Self::GameIsInstalled,
            "game.is_favourite" => Self::GameIsFavourite,
            "game.is_running" => Self::GameIsRunning,
            "game.critic_score" => Self::GameCriticScore,
            "game.achievements_pct" => Self::GameAchievementsPct,
            "game.has_cover" => Self::GameHasCover,
            "game.has_hero" => Self::GameHasHero,
            "game.has_logo" => Self::GameHasLogo,
            "game.has_icon" => Self::GameHasIcon,
            "game.has_video" => Self::GameHasVideo,
            "library.total_count" => Self::LibraryTotalCount,
            "library.filtered_count" => Self::LibraryFilteredCount,
            "library.installed_count" => Self::LibraryInstalledCount,
            "library.active_filter" => Self::LibraryActiveFilter,
            "session.clock_hm" => Self::SessionClockHm,
            "session.active_downloads" => Self::SessionActiveDownloads,
            "session.controller_connected" => Self::SessionControllerConnected,
            _ => bail!("unknown data-binding path `{path}`"),
        };
        Ok(field)
    }
}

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
}

/// Typed host snapshot for evaluating `Expr` against the currently selected
/// game, library summary, live session, author options, and local `scene.state`.
#[derive(Clone, Debug, Default)]
pub struct GameBinding<'a> {
    pub title: &'a str,
    pub sort_title: &'a str,
    pub runner: &'a str,
    pub platform: &'a str,
    pub developer: &'a str,
    pub publisher: &'a str,
    pub release_year: Option<i32>,
    pub genres: &'a [String],
    pub tags: &'a [String],
    pub playtime_mins: u64,
    pub last_played_days: Option<u32>,
    pub is_installed: bool,
    pub is_favourite: bool,
    pub is_running: bool,
    pub critic_score: Option<u8>,
    pub achievements_pct: Option<u8>,
    pub has_cover: bool,
    pub has_hero: bool,
    pub has_logo: bool,
    pub has_icon: bool,
    pub has_video: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LibraryBinding<'a> {
    pub total_count: usize,
    pub filtered_count: usize,
    pub installed_count: usize,
    pub active_filter: &'a str,
}

#[derive(Clone, Debug, Default)]
pub struct SessionBinding<'a> {
    pub clock_hm: &'a str,
    pub active_downloads: usize,
    pub controller_connected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct EvalContext<'a> {
    pub game: Option<&'a GameBinding<'a>>,
    pub library: LibraryBinding<'a>,
    pub session: SessionBinding<'a>,
    pub options: Option<&'a BTreeMap<String, Value>>,
    pub state: Option<&'a SceneState>,
}

impl<'a> EvalContext<'a> {
    pub fn resolve(&'a self, field: &FieldRef) -> BoundValue<'a> {
        match field {
            FieldRef::GameTitle => self
                .game
                .map_or(BoundValue::Null, |g| BoundValue::Str(g.title)),
            FieldRef::GameSortTitle => self
                .game
                .map_or(BoundValue::Null, |g| BoundValue::Str(g.sort_title)),
            FieldRef::GameRunner => self
                .game
                .map_or(BoundValue::Null, |g| BoundValue::Str(g.runner)),
            FieldRef::GamePlatform => self
                .game
                .map_or(BoundValue::Null, |g| BoundValue::Str(g.platform)),
            FieldRef::GameDeveloper => self
                .game
                .map_or(BoundValue::Null, |g| BoundValue::Str(g.developer)),
            FieldRef::GamePublisher => self
                .game
                .map_or(BoundValue::Null, |g| BoundValue::Str(g.publisher)),
            FieldRef::GameReleaseYear => self
                .game
                .and_then(|g| g.release_year)
                .map_or(BoundValue::Null, |y| BoundValue::Number(f64::from(y))),
            FieldRef::GameGenres => self
                .game
                .map_or(BoundValue::Null, |g| BoundValue::StrList(g.genres)),
            FieldRef::GameTags => self
                .game
                .map_or(BoundValue::Null, |g| BoundValue::StrList(g.tags)),
            FieldRef::GamePlaytimeMins => self.game.map_or(BoundValue::Null, |g| {
                BoundValue::Number(g.playtime_mins as f64)
            }),
            FieldRef::GameLastPlayedDays => self
                .game
                .and_then(|g| g.last_played_days)
                .map_or(BoundValue::Null, |d| BoundValue::Number(f64::from(d))),
            FieldRef::GameIsInstalled => self.game.map_or(BoundValue::Bool(false), |g| {
                BoundValue::Bool(g.is_installed)
            }),
            FieldRef::GameIsFavourite => self.game.map_or(BoundValue::Bool(false), |g| {
                BoundValue::Bool(g.is_favourite)
            }),
            FieldRef::GameIsRunning => self
                .game
                .map_or(BoundValue::Bool(false), |g| BoundValue::Bool(g.is_running)),
            FieldRef::GameCriticScore => self
                .game
                .and_then(|g| g.critic_score)
                .map_or(BoundValue::Null, |s| BoundValue::Number(f64::from(s))),
            FieldRef::GameAchievementsPct => self
                .game
                .and_then(|g| g.achievements_pct)
                .map_or(BoundValue::Null, |p| BoundValue::Number(f64::from(p))),
            FieldRef::GameHasCover => self
                .game
                .map_or(BoundValue::Bool(false), |g| BoundValue::Bool(g.has_cover)),
            FieldRef::GameHasHero => self
                .game
                .map_or(BoundValue::Bool(false), |g| BoundValue::Bool(g.has_hero)),
            FieldRef::GameHasLogo => self
                .game
                .map_or(BoundValue::Bool(false), |g| BoundValue::Bool(g.has_logo)),
            FieldRef::GameHasIcon => self
                .game
                .map_or(BoundValue::Bool(false), |g| BoundValue::Bool(g.has_icon)),
            FieldRef::GameHasVideo => self
                .game
                .map_or(BoundValue::Bool(false), |g| BoundValue::Bool(g.has_video)),
            FieldRef::LibraryTotalCount => BoundValue::Number(self.library.total_count as f64),
            FieldRef::LibraryFilteredCount => {
                BoundValue::Number(self.library.filtered_count as f64)
            }
            FieldRef::LibraryInstalledCount => {
                BoundValue::Number(self.library.installed_count as f64)
            }
            FieldRef::LibraryActiveFilter => BoundValue::Str(self.library.active_filter),
            FieldRef::SessionClockHm => BoundValue::Str(self.session.clock_hm),
            FieldRef::SessionActiveDownloads => {
                BoundValue::Number(self.session.active_downloads as f64)
            }
            FieldRef::SessionControllerConnected => {
                BoundValue::Bool(self.session.controller_connected)
            }
            FieldRef::Option(key) => match self.options.and_then(|m| m.get(key)) {
                Some(Value::Bool(b)) => BoundValue::Bool(*b),
                Some(Value::Number(n)) => n.as_f64().map_or(BoundValue::Null, BoundValue::Number),
                Some(Value::String(s)) => BoundValue::Str(s.as_str()),
                _ => BoundValue::Null,
            },
            FieldRef::State(key) => match self.state.and_then(|s| s.get(key)) {
                Some(StateValue::Bool(b)) => BoundValue::Bool(*b),
                Some(StateValue::Enum(s)) => BoundValue::Str(s.as_str()),
                None => BoundValue::Null,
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
            tokens: &tokens,
            pos: 0,
            depth: 0,
        };
        let expr = parser.parse_or()?;
        ensure!(
            parser.pos == tokens.len(),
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
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    LParen,
    RParen,
}

fn tokenize(input: &str) -> Result<Vec<Token>> {
    let mut out = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while let Some(&ch) = chars.get(i) {
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        ensure!(
            out.len() < MAX_EXPR_TOKENS,
            "expression exceeds {MAX_EXPR_TOKENS} tokens"
        );
        match ch {
            '(' => {
                out.push(Token::LParen);
                i += 1;
            }
            ')' => {
                out.push(Token::RParen);
                i += 1;
            }
            '!' => {
                if chars.get(i + 1) == Some(&'=') {
                    out.push(Token::Ne);
                    i += 2;
                } else {
                    out.push(Token::Not);
                    i += 1;
                }
            }
            '=' => {
                ensure!(
                    chars.get(i + 1) == Some(&'='),
                    "expected `==` in expression"
                );
                out.push(Token::Eq);
                i += 2;
            }
            '&' => {
                ensure!(
                    chars.get(i + 1) == Some(&'&'),
                    "expected `&&` in expression"
                );
                out.push(Token::And);
                i += 2;
            }
            '|' => {
                ensure!(
                    chars.get(i + 1) == Some(&'|'),
                    "expected `||` in expression"
                );
                out.push(Token::Or);
                i += 2;
            }
            '<' => {
                if chars.get(i + 1) == Some(&'=') {
                    out.push(Token::Le);
                    i += 2;
                } else {
                    out.push(Token::Lt);
                    i += 1;
                }
            }
            '>' => {
                if chars.get(i + 1) == Some(&'=') {
                    out.push(Token::Ge);
                    i += 2;
                } else {
                    out.push(Token::Gt);
                    i += 1;
                }
            }
            '\'' | '"' => {
                let quote = ch;
                i += 1;
                let mut buf = String::new();
                let mut closed = false;
                while let Some(&c) = chars.get(i) {
                    if c == '\\' {
                        let Some(&esc) = chars.get(i + 1) else {
                            bail!("unterminated escape in expression string");
                        };
                        buf.push(esc);
                        i += 2;
                    } else if c == quote {
                        closed = true;
                        i += 1;
                        break;
                    } else {
                        buf.push(c);
                        i += 1;
                    }
                }
                ensure!(closed, "unterminated string literal in expression");
                out.push(Token::Str(buf));
            }
            c if c.is_ascii_digit()
                || (c == '-' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) =>
            {
                let mut buf = String::new();
                buf.push(c);
                i += 1;
                let mut seen_dot = false;
                while let Some(&d) = chars.get(i) {
                    if d.is_ascii_digit() {
                        buf.push(d);
                        i += 1;
                    } else if d == '.' && !seen_dot {
                        seen_dot = true;
                        buf.push(d);
                        i += 1;
                    } else {
                        break;
                    }
                }
                let n: f64 = buf
                    .parse()
                    .map_err(|_| anyhow::anyhow!("invalid number `{buf}` in expression"))?;
                ensure!(n.is_finite(), "non-finite number in expression");
                out.push(Token::Num(n));
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut buf = String::new();
                while let Some(&d) = chars.get(i) {
                    if d.is_ascii_alphanumeric() || matches!(d, '_' | '.' | '-') {
                        buf.push(d);
                        i += 1;
                    } else {
                        break;
                    }
                }
                match buf.as_str() {
                    "true" => out.push(Token::Bool(true)),
                    "false" => out.push(Token::Bool(false)),
                    "in" => out.push(Token::In),
                    _ => out.push(Token::Ident(buf)),
                }
            }
            other => bail!("unexpected character `{other}` in expression"),
        }
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn bump(&mut self) -> Option<&Token> {
        let t = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(t)
    }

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
        while matches!(self.peek(), Some(Token::Or)) {
            self.bump();
            let rhs = self.parse_and()?;
            lhs = Expr::Or(Box::new(lhs), Box::new(rhs));
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr> {
        self.enter()?;
        let mut lhs = self.parse_cmp()?;
        while matches!(self.peek(), Some(Token::And)) {
            self.bump();
            let rhs = self.parse_cmp()?;
            lhs = Expr::And(Box::new(lhs), Box::new(rhs));
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<Expr> {
        self.enter()?;
        let lhs = self.parse_unary()?;
        let op = match self.peek() {
            Some(Token::Eq) => Some(CmpOp::Eq),
            Some(Token::Ne) => Some(CmpOp::Ne),
            Some(Token::Lt) => Some(CmpOp::Lt),
            Some(Token::Le) => Some(CmpOp::Le),
            Some(Token::Gt) => Some(CmpOp::Gt),
            Some(Token::Ge) => Some(CmpOp::Ge),
            Some(Token::In) => Some(CmpOp::In),
            _ => None,
        };
        let out = if let Some(op) = op {
            self.bump();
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
        let out = if matches!(self.peek(), Some(Token::Not)) {
            self.bump();
            Expr::Not(Box::new(self.parse_unary()?))
        } else {
            self.parse_primary()?
        };
        self.depth -= 1;
        Ok(out)
    }

    fn parse_primary(&mut self) -> Result<Expr> {
        match self.bump() {
            Some(Token::Bool(b)) => Ok(Expr::Lit(Literal::Bool(*b))),
            Some(Token::Num(n)) => Ok(Expr::Lit(Literal::Number(*n))),
            Some(Token::Str(s)) => Ok(Expr::Lit(Literal::Str(s.clone()))),
            Some(Token::Ident(path)) => Ok(Expr::Field(FieldRef::parse(path)?)),
            Some(Token::LParen) => {
                let inner = self.parse_or()?;
                ensure!(
                    matches!(self.bump(), Some(Token::RParen)),
                    "missing closing `)` in expression"
                );
                Ok(inner)
            }
            other => bail!("unexpected token `{other:?}` in expression"),
        }
    }
}
