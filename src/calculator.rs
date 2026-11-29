use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::f64::consts::{E, PI};

pub(crate) type CalcResult<T> = Result<T, String>;

const MAX_PARSE_DEPTH: u8 = 64;
const MAX_CALL_DEPTH: u8 = 32;
const MAX_PLOT_CURVES: usize = 6;

const BUILTIN_FUNCTIONS: &[&str] = &[
    "abs", "acos", "asin", "atan", "ceil", "cos", "exp", "floor", "ln", "log", "log10", "round",
    "sin", "sqrt", "tan",
];

// (command name, appends trailing space when completed)
const COMMANDS: &[(&str, bool)] = &[
    ("def", true),
    ("deg", false),
    ("del", true),
    ("graph", false),
    ("plot", true),
    ("quit", false),
    ("rad", false),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Completion {
    pub(crate) insert: String,
    pub(crate) label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Expr {
    Number(f64),
    Var(String),
    Neg(Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UserFunction {
    pub(crate) params: Vec<String>,
    pub(crate) source: String,
    pub(crate) body: Expr,
}

impl UserFunction {
    pub(crate) fn signature(&self, name: &str) -> String {
        format!("{name}({})", self.params.join(", "))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlotCurve {
    pub(crate) label: String,
    pub(crate) expr: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlotSpec {
    pub(crate) curves: Vec<PlotCurve>,
    pub(crate) x_bounds: Option<[f64; 2]>,
    pub(crate) y_bounds: Option<[f64; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outcome {
    Value(f64),
    DefinedFn { signature: String, source: String },
    Deleted { name: String, is_function: bool },
    Plot(PlotSpec),
    ClearPlot,
    SetDegrees(bool),
    FocusGraph,
    SetGraphVisible(bool),
    Quit,
}

enum Statement {
    Eval(Expr),
    AssignVar {
        name: String,
        expr: Expr,
    },
    DefineFn {
        name: String,
        func: UserFunction,
    },
    Delete {
        name: String,
    },
    Plot(PlotSpec),
    ClearPlot,
    SetDegrees(bool),
    FocusGraph,
    SetGraphVisible(bool),
    Quit,
}

#[derive(Default)]
pub(crate) struct Calculator {
    variables: BTreeMap<String, f64>,
    functions: BTreeMap<String, UserFunction>,
    answer: Option<f64>,
    pub(crate) degrees: bool,
}

impl Calculator {
    pub(crate) fn with_functions(functions: BTreeMap<String, UserFunction>) -> Self {
        Self {
            functions,
            ..Default::default()
        }
    }

    pub(crate) fn preview(&self, input: &str) -> CalcResult<Outcome> {
        match self.parse_statement(input)? {
            Statement::Eval(expr) | Statement::AssignVar { expr, .. } => {
                self.eval_expr(&expr, &[]).map(Outcome::Value)
            }
            Statement::DefineFn { name, func } => Ok(Outcome::DefinedFn {
                signature: func.signature(&name),
                source: func.source,
            }),
            Statement::Delete { name } => self.check_delete(&name),
            Statement::Plot(spec) => Ok(Outcome::Plot(spec)),
            Statement::ClearPlot => Ok(Outcome::ClearPlot),
            Statement::SetDegrees(degrees) => Ok(Outcome::SetDegrees(degrees)),
            Statement::FocusGraph => Ok(Outcome::FocusGraph),
            Statement::SetGraphVisible(visible) => Ok(Outcome::SetGraphVisible(visible)),
            Statement::Quit => Ok(Outcome::Quit),
        }
    }

    pub(crate) fn submit(&mut self, input: &str) -> CalcResult<Outcome> {
        match self.parse_statement(input)? {
            Statement::Eval(expr) => {
                let value = self.eval_expr(&expr, &[])?;
                self.answer = Some(value);
                Ok(Outcome::Value(value))
            }
            Statement::AssignVar { name, expr } => {
                let value = self.eval_expr(&expr, &[])?;
                self.variables.insert(name, value);
                self.answer = Some(value);
                Ok(Outcome::Value(value))
            }
            Statement::DefineFn { name, func } => {
                let signature = func.signature(&name);
                let source = func.source.clone();
                self.functions.insert(name, func);
                Ok(Outcome::DefinedFn { signature, source })
            }
            Statement::Delete { name } => {
                let outcome = self.check_delete(&name)?;
                if let Outcome::Deleted { is_function, .. } = outcome {
                    if is_function {
                        self.functions.remove(&name);
                    } else {
                        self.variables.remove(&name);
                    }
                }
                Ok(outcome)
            }
            Statement::Plot(spec) => Ok(Outcome::Plot(spec)),
            Statement::ClearPlot => Ok(Outcome::ClearPlot),
            Statement::SetDegrees(degrees) => {
                self.degrees = degrees;
                Ok(Outcome::SetDegrees(degrees))
            }
            Statement::FocusGraph => Ok(Outcome::FocusGraph),
            Statement::SetGraphVisible(visible) => Ok(Outcome::SetGraphVisible(visible)),
            Statement::Quit => Ok(Outcome::Quit),
        }
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = (&str, f64)> {
        self.answer.map(|value| ("ans", value)).into_iter().chain(
            self.variables
                .iter()
                .map(|(name, &value)| (name.as_str(), value)),
        )
    }

    pub(crate) fn functions(&self) -> &BTreeMap<String, UserFunction> {
        &self.functions
    }

    pub(crate) fn eval_expr(&self, expr: &Expr, locals: &[(&str, f64)]) -> CalcResult<f64> {
        self.eval_expr_depth(expr, locals, 0)
    }

    fn eval_expr_depth(
        &self,
        expr: &Expr,
        locals: &[(&str, f64)],
        call_depth: u8,
    ) -> CalcResult<f64> {
        match expr {
            Expr::Number(value) => Ok(*value),
            Expr::Var(name) => self.lookup(name, locals),
            Expr::Neg(inner) => finite(-self.eval_expr_depth(inner, locals, call_depth)?),
            Expr::Binary(op, left, right) => {
                let left = self.eval_expr_depth(left, locals, call_depth)?;
                let right = self.eval_expr_depth(right, locals, call_depth)?;
                finite(match op {
                    BinOp::Add => left + right,
                    BinOp::Sub => left - right,
                    BinOp::Mul => left * right,
                    BinOp::Div | BinOp::Mod if right == 0.0 => return Err("Division by zero".into()),
                    BinOp::Div => left / right,
                    BinOp::Mod => left.rem_euclid(right),
                    BinOp::Pow => left.powf(right),
                })
            }
            Expr::Call(name, args) => {
                let mut evaluated = Vec::with_capacity(args.len());
                for arg in args {
                    evaluated.push(self.eval_expr_depth(arg, locals, call_depth)?);
                }
                if let Some(builtin) = builtin_function(name) {
                    if evaluated.len() != 1 {
                        return Err(arity_error(name, 1, evaluated.len()));
                    }
                    return self.eval_builtin(name, builtin, evaluated[0]);
                }
                let func = self
                    .functions
                    .get(name)
                    .ok_or_else(|| format!("Unknown function '{name}'"))?;
                if evaluated.len() != func.params.len() {
                    return Err(arity_error(name, func.params.len(), evaluated.len()));
                }
                if call_depth >= MAX_CALL_DEPTH {
                    return Err("Function call depth exceeded".into());
                }
                let bound: Vec<(&str, f64)> = func
                    .params
                    .iter()
                    .map(String::as_str)
                    .zip(evaluated)
                    .collect();
                self.eval_expr_depth(&func.body, &bound, call_depth + 1)
            }
        }
    }

    fn eval_builtin(&self, name: &str, function: fn(f64) -> f64, value: f64) -> CalcResult<f64> {
        finite(match name {
            "sin" | "cos" | "tan" => {
                let angle = if self.degrees {
                    value.to_radians()
                } else {
                    value
                };
                // pi is inexact, so sin(pi) is ~1e-16: a result within the angle's rounding error
                // is zero. The cap keeps huge angles, whose error is not small, from collapsing.
                let noise = (angle.abs() * f64::EPSILON).min(1e-9);
                let exact = |result: f64| if result.abs() <= noise { 0.0 } else { result };
                match name {
                    "tan" => exact(angle.sin()) / exact(angle.cos()),
                    _ => exact(function(angle)),
                }
            }
            "asin" | "acos" | "atan" if self.degrees => function(value).to_degrees(),
            _ => function(value),
        })
    }

    fn lookup(&self, name: &str, locals: &[(&str, f64)]) -> CalcResult<f64> {
        if let Some((_, value)) = locals.iter().rev().find(|(param, _)| *param == name) {
            return Ok(*value);
        }
        match name {
            "pi" => Some(PI),
            "e" => Some(E),
            "ans" => return self.answer.ok_or_else(|| "No previous result yet".into()),
            _ => self.variables.get(name).copied(),
        }
        .ok_or_else(|| format!("Unknown variable '{name}'"))
    }

    fn check_delete(&self, name: &str) -> CalcResult<Outcome> {
        if builtin_function(name).is_some() || is_reserved(name) {
            return Err(format!("Cannot delete built-in '{name}'"));
        }
        if self.functions.contains_key(name) {
            return Ok(Outcome::Deleted {
                name: name.to_owned(),
                is_function: true,
            });
        }
        if self.variables.contains_key(name) {
            return Ok(Outcome::Deleted {
                name: name.to_owned(),
                is_function: false,
            });
        }
        Err(format!("Unknown function or variable '{name}'"))
    }

    fn parse_statement(&self, input: &str) -> CalcResult<Statement> {
        let trimmed = input.trim();
        if let Some(rest) = trimmed.strip_prefix(':') {
            return self.parse_command(rest);
        }
        if let Some((lhs, rhs)) = trimmed.split_once('=') {
            let name = lhs.trim();
            if !is_valid_identifier(name) {
                if name.contains('(') {
                    return Err("Use ':def f(x) = ...' to define a function".into());
                }
                return Err("Assignment needs a name, e.g. x = 54".into());
            }
            if is_reserved(name) {
                return Err(format!("'{name}' is reserved"));
            }
            let expr = parse_expr(rhs)?;
            return Ok(Statement::AssignVar {
                name: name.to_owned(),
                expr,
            });
        }
        Ok(Statement::Eval(parse_expr(trimmed)?))
    }

    fn parse_command(&self, rest: &str) -> CalcResult<Statement> {
        let rest = rest.trim_start();
        let cmd_len = rest
            .bytes()
            .take_while(|b| !b.is_ascii_whitespace())
            .count();
        let (cmd, args) = rest.split_at(cmd_len);
        let args = args.trim();
        match cmd.to_ascii_lowercase().as_str() {
            "def" => {
                let (name, func) = parse_function_def(args)?;
                self.validate_function_def(&name, &func)?;
                Ok(Statement::DefineFn { name, func })
            }
            "del" => {
                if !is_valid_identifier(args) {
                    return Err("Usage: :del <name>".into());
                }
                Ok(Statement::Delete {
                    name: args.to_owned(),
                })
            }
            "plot" => self.parse_plot_command(args),
            "deg" => {
                if !args.is_empty() {
                    return Err("Usage: :deg".into());
                }
                Ok(Statement::SetDegrees(true))
            }
            "rad" => {
                if !args.is_empty() {
                    return Err("Usage: :rad".into());
                }
                Ok(Statement::SetDegrees(false))
            }
            "graph" => match args.to_ascii_lowercase().as_str() {
                "" => Ok(Statement::FocusGraph),
                "show" => Ok(Statement::SetGraphVisible(true)),
                "hide" => Ok(Statement::SetGraphVisible(false)),
                _ => Err("Usage: :graph [show|hide]".into()),
            },
            "quit" => {
                if !args.is_empty() {
                    return Err("Usage: :quit".into());
                }
                Ok(Statement::Quit)
            }
            "" => Err("Expected a command: :def, :del, :plot, :graph, :deg, :rad, or :quit".into()),
            _ => Err(format!("Unknown command ':{cmd}'")),
        }
    }

    /// Returns `(replace_start_byte, candidates)` for tab-completion at `cursor`.
    pub(crate) fn complete(&self, input: &str, cursor: usize) -> Option<(usize, Vec<Completion>)> {
        if cursor > input.len() || !input.is_char_boundary(cursor) {
            return None;
        }
        let after = &input[cursor..];
        // Avoid mangling an identifier when the cursor is in the middle of a word.
        if after.bytes().next().is_some_and(identifier_byte) {
            return None;
        }
        let followed_by_paren = after.bytes().next() == Some(b'(');
        let followed_by_space = after
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_whitespace());

        let before = &input[..cursor];
        let trimmed = before.trim_start();
        let trim_offset = before.len() - trimmed.len();

        if let Some(after_colon) = trimmed.strip_prefix(':') {
            return self.complete_command(
                after_colon,
                trim_offset,
                before,
                followed_by_paren,
                followed_by_space,
            );
        }

        self.complete_expr_token(before, followed_by_paren, true, &[], None)
    }

    fn complete_command(
        &self,
        after_colon: &str,
        trim_offset: usize,
        before: &str,
        followed_by_paren: bool,
        followed_by_space: bool,
    ) -> Option<(usize, Vec<Completion>)> {
        let Some(ws_pos) = after_colon.bytes().position(|b| b.is_ascii_whitespace()) else {
            let prefix = after_colon.to_ascii_lowercase();
            let candidates: Vec<Completion> = COMMANDS
                .iter()
                .filter(|(name, _)| name.starts_with(&prefix))
                .map(|&(name, takes_arg)| {
                    let suffix = if takes_arg && !followed_by_space {
                        " "
                    } else {
                        ""
                    };
                    Completion {
                        insert: format!(":{name}{suffix}"),
                        label: format!(":{name}"),
                    }
                })
                .collect();
            return (!candidates.is_empty()).then_some((trim_offset, candidates));
        };

        let (cmd, rest) = after_colon.split_at(ws_pos);
        let arg_part = rest.trim_start();
        let arg_start = before.len() - arg_part.len();

        match cmd.to_ascii_lowercase().as_str() {
            "graph" => {
                if arg_part.bytes().any(|b| b.is_ascii_whitespace()) {
                    return None;
                }
                let prefix = arg_part.to_ascii_lowercase();
                let candidates: Vec<Completion> = ["hide", "show"]
                    .into_iter()
                    .filter(|sub| sub.starts_with(&prefix))
                    .map(|sub| Completion {
                        insert: sub.to_owned(),
                        label: sub.to_owned(),
                    })
                    .collect();
                (!candidates.is_empty()).then_some((arg_start, candidates))
            }
            "del" => {
                if arg_part.bytes().any(|b| b.is_ascii_whitespace()) {
                    return None;
                }
                let names: BTreeSet<&str> = self
                    .functions
                    .keys()
                    .chain(self.variables.keys())
                    .map(String::as_str)
                    .filter(|name| name.starts_with(arg_part))
                    .collect();
                let candidates: Vec<Completion> = names
                    .into_iter()
                    .map(|name| Completion {
                        insert: name.to_owned(),
                        label: name.to_owned(),
                    })
                    .collect();
                (!candidates.is_empty()).then_some((arg_start, candidates))
            }
            "def" => {
                let (header, _) = arg_part.split_once('=')?;
                let params = extract_def_params(header);
                self.complete_expr_token(before, followed_by_paren, false, &params, None)
            }
            "plot" => {
                self.complete_expr_token(before, followed_by_paren, true, &[], Some(arg_start))
            }
            _ => None,
        }
    }

    fn complete_expr_token(
        &self,
        before: &str,
        followed_by_paren: bool,
        allow_ans: bool,
        extra_vars: &[&str],
        plot_arg_start: Option<usize>,
    ) -> Option<(usize, Vec<Completion>)> {
        let bytes = before.as_bytes();
        let mut token_start = bytes.len();
        while token_start > 0 && identifier_byte(bytes[token_start - 1]) {
            token_start -= 1;
        }
        let prefix = &before[token_start..];
        if prefix.is_empty() || !prefix.bytes().next().is_some_and(identifier_start) {
            return None;
        }
        if token_start > 0 && bytes[token_start - 1] == b'.' {
            return None;
        }

        let mut candidates: Vec<Completion> = Vec::new();
        if plot_arg_start == Some(token_start)
            && "clear".starts_with(&prefix.to_ascii_lowercase())
        {
            candidates.push(Completion {
                insert: "clear".into(),
                label: "clear".into(),
            });
        }

        for &name in BUILTIN_FUNCTIONS {
            if name.starts_with(prefix) {
                let insert = if followed_by_paren {
                    name.to_owned()
                } else {
                    format!("{name}(")
                };
                candidates.push(Completion {
                    insert,
                    label: format!("{name}()"),
                });
            }
        }

        for (name, func) in &self.functions {
            if name.starts_with(prefix) {
                let insert = if followed_by_paren {
                    name.clone()
                } else if func.params.is_empty() {
                    format!("{name}()")
                } else {
                    format!("{name}(")
                };
                candidates.push(Completion {
                    insert,
                    label: format!("{name}()"),
                });
            }
        }

        for &constant in &["e", "pi"] {
            if constant.starts_with(prefix) {
                candidates.push(Completion {
                    insert: constant.into(),
                    label: constant.into(),
                });
            }
        }
        if allow_ans && self.answer.is_some() && "ans".starts_with(prefix) {
            candidates.push(Completion {
                insert: "ans".into(),
                label: "ans".into(),
            });
        }

        for name in self.variables.keys().map(String::as_str).chain(extra_vars.iter().copied()) {
            if name.starts_with(prefix) {
                candidates.push(Completion {
                    insert: name.to_owned(),
                    label: name.to_owned(),
                });
            }
        }

        candidates.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.insert.cmp(&b.insert)));
        candidates.dedup_by(|a, b| a.insert == b.insert);
        (!candidates.is_empty()).then_some((token_start, candidates))
    }

    fn validate_function_def(&self, name: &str, func: &UserFunction) -> CalcResult<()> {
        validate_calls_in_expr(&func.body, |callee, arg_count| {
            if callee == name {
                return Err(format!("Recursive function call to '{name}' is not allowed"));
            }
            if builtin_function(callee).is_some() {
                if arg_count != 1 {
                    return Err(arity_error(callee, 1, arg_count));
                }
                return Ok(());
            }
            match self.functions.get(callee) {
                Some(target) if target.params.len() == arg_count => Ok(()),
                Some(target) => Err(arity_error(callee, target.params.len(), arg_count)),
                None => Err(format!("Unknown function '{callee}'")),
            }
        })?;

        // Verify that adding/updating `name` does not introduce a mutual recursion cycle.
        let mut visiting = HashSet::new();
        visiting.insert(name);
        if expr_reaches(&func.body, name, &self.functions, &mut visiting) {
            return Err(format!("Recursive function cycle involving '{name}'"));
        }
        Ok(())
    }

    fn parse_plot_command(&self, args: &str) -> CalcResult<Statement> {
        if args.is_empty() {
            return Err("Usage: :plot <expr> [; <expr>...] [xmin..xmax] [ymin..ymax]".into());
        }
        if args.eq_ignore_ascii_case("clear") || args.eq_ignore_ascii_case("off") {
            return Ok(Statement::ClearPlot);
        }

        let (curves_part, ranges) = self.extract_plot_ranges(args)?;
        let (x_bounds, y_bounds) = match ranges.as_slice() {
            [] => (None, None),
            [x] => (Some(*x), None),
            [x, y] => (Some(*x), Some(*y)),
            _ => return Err("Expected at most two ranges: [xmin..xmax] [ymin..ymax]".into()),
        };

        let mut curves = Vec::new();
        for segment in curves_part.split(';') {
            let segment = segment.trim();
            if segment.is_empty() {
                return Err("Empty curve in :plot".into());
            }
            if curves.len() == MAX_PLOT_CURVES {
                return Err(format!("At most {MAX_PLOT_CURVES} curves can be plotted"));
            }
            let curve = self.parse_plot_curve(segment)?;
            curves.push(curve);
        }
        if curves.is_empty() {
            return Err("Usage: :plot <expr> [; <expr>...] [xmin..xmax] [ymin..ymax]".into());
        }
        Ok(Statement::Plot(PlotSpec {
            curves,
            x_bounds,
            y_bounds,
        }))
    }

    fn extract_plot_ranges<'a>(&self, input: &'a str) -> CalcResult<(&'a str, Vec<[f64; 2]>)> {
        let mut rest = input.trim_end();
        let mut ranges = Vec::new();
        while let Some(before_close) = rest.strip_suffix(']') {
            let open = before_close
                .rfind('[')
                .ok_or_else(|| "Unmatched ']' in plot range".to_owned())?;
            let inside = &before_close[open + 1..];
            if inside.contains(']') {
                return Err("Invalid plot range syntax; use [min..max]".into());
            }
            let (min_src, max_src) = inside
                .split_once("..")
                .ok_or_else(|| "Range must use '..' e.g. [-10..10]".to_owned())?;
            if max_src.contains("..") {
                return Err("Range must use a single '..' e.g. [-10..10]".into());
            }
            let min = self.eval_expr(&parse_expr(min_src)?, &[])?;
            let max = self.eval_expr(&parse_expr(max_src)?, &[])?;
            if min >= max {
                return Err("Plot range minimum must be less than maximum".into());
            }
            ranges.push([min, max]);
            rest = before_close[..open].trim_end();
        }
        if rest.contains('[') || rest.contains(']') {
            return Err("Place plot ranges at the end, e.g. :plot sin(x) [-pi..pi]".into());
        }
        ranges.reverse();
        Ok((rest, ranges))
    }

    fn parse_plot_curve(&self, segment: &str) -> CalcResult<PlotCurve> {
        // Shorthand: `:plot f` or `:plot sin` plots `f(x)` / `sin(x)`.
        let (label, expr) = if is_valid_identifier(segment) && segment != "x" {
            if builtin_function(segment).is_some() {
                (
                    format!("{segment}(x)"),
                    Expr::Call(segment.to_owned(), vec![Expr::Var("x".into())]),
                )
            } else if let Some(func) = self.functions.get(segment) {
                if func.params.len() == 1 {
                    (
                        format!("{segment}(x)"),
                        Expr::Call(segment.to_owned(), vec![Expr::Var("x".into())]),
                    )
                } else {
                    return Err(format!(
                        "Function '{segment}' takes {} arguments; call it with x explicitly",
                        func.params.len()
                    ));
                }
            } else {
                (segment.to_owned(), parse_expr(segment)?)
            }
        } else {
            (segment.to_owned(), parse_expr(segment)?)
        };

        self.validate_plot_expr(&expr)?;
        Ok(PlotCurve { label, expr })
    }

    fn validate_plot_expr(&self, expr: &Expr) -> CalcResult<()> {
        validate_calls_in_expr(expr, |callee, arg_count| {
            if builtin_function(callee).is_some() {
                if arg_count != 1 {
                    return Err(arity_error(callee, 1, arg_count));
                }
                return Ok(());
            }
            match self.functions.get(callee) {
                Some(target) if target.params.len() == arg_count => Ok(()),
                Some(target) => Err(arity_error(callee, target.params.len(), arg_count)),
                None => Err(format!("Unknown function '{callee}'")),
            }
        })?;
        validate_vars_in_expr(expr, |name| {
            if name == "x" || name == "pi" || name == "e" || self.variables.contains_key(name) {
                Ok(())
            } else if name == "ans" {
                if self.answer.is_some() {
                    Ok(())
                } else {
                    Err("No previous result yet".into())
                }
            } else {
                Err(format!(
                    "Unknown variable '{name}' (use 'x' as the plot variable)"
                ))
            }
        })
    }
}

fn extract_def_params(header: &str) -> Vec<&str> {
    let header = header.trim();
    let Some(open) = header.find('(') else {
        return Vec::new();
    };
    let Some(close) = header.rfind(')') else {
        return Vec::new();
    };
    if close <= open {
        return Vec::new();
    }
    header[open + 1..close]
        .split(',')
        .map(str::trim)
        .filter(|param| is_valid_identifier(param) && !is_reserved(param))
        .collect()
}

/// Parses `name(p1, p2) = body` (without leading `:def`).
pub(crate) fn parse_function_def(input: &str) -> CalcResult<(String, UserFunction)> {
    let (header, body_src) = input
        .split_once('=')
        .ok_or_else(|| "Usage: :def f(x) = <expr>".to_owned())?;
    let header = header.trim();
    let body_src = body_src.trim();
    if body_src.is_empty() {
        return Err("Function body cannot be empty".into());
    }

    let open = header
        .find('(')
        .ok_or_else(|| "Usage: :def f(x) = <expr>".to_owned())?;
    if !header.ends_with(')') {
        return Err("Expected ')' after parameter list".into());
    }
    let name = header[..open].trim();
    if !is_valid_identifier(name) {
        return Err("Function name must start with a letter or '_'".into());
    }
    if is_reserved(name) {
        return Err(format!("'{name}' is reserved"));
    }
    if builtin_function(name).is_some() {
        return Err(format!("Cannot redefine built-in function '{name}'"));
    }

    let params_str = header[open + 1..header.len() - 1].trim();
    let mut params = Vec::new();
    if !params_str.is_empty() {
        for raw in params_str.split(',') {
            let param = raw.trim();
            if !is_valid_identifier(param) {
                return Err(format!("Invalid parameter name '{param}'"));
            }
            if is_reserved(param) {
                return Err(format!("'{param}' is reserved and cannot be a parameter"));
            }
            if params.iter().any(|existing| existing == param) {
                return Err(format!("Duplicate parameter '{param}'"));
            }
            params.push(param.to_owned());
        }
    }

    let body = parse_expr(body_src)?;
    if expr_uses_var(&body, "ans") {
        return Err("Saved functions cannot reference 'ans'".into());
    }

    Ok((
        name.to_owned(),
        UserFunction {
            params,
            source: body_src.to_owned(),
            body,
        },
    ))
}

pub(crate) fn has_cycle(name: &str, functions: &BTreeMap<String, UserFunction>) -> bool {
    let Some(func) = functions.get(name) else {
        return false;
    };
    let mut visiting = HashSet::new();
    visiting.insert(name);
    expr_reaches(&func.body, name, functions, &mut visiting)
}

fn expr_reaches<'a>(
    expr: &'a Expr,
    target: &str,
    functions: &'a BTreeMap<String, UserFunction>,
    visiting: &mut HashSet<&'a str>,
) -> bool {
    match expr {
        Expr::Number(_) | Expr::Var(_) => false,
        Expr::Neg(inner) => expr_reaches(inner, target, functions, visiting),
        Expr::Binary(_, left, right) => {
            expr_reaches(left, target, functions, visiting)
                || expr_reaches(right, target, functions, visiting)
        }
        Expr::Call(callee, args) => {
            if args
                .iter()
                .any(|arg| expr_reaches(arg, target, functions, visiting))
            {
                return true;
            }
            if callee == target {
                return true;
            }
            if let Some(func) = functions.get(callee.as_str())
                && visiting.insert(callee.as_str())
            {
                let reached = expr_reaches(&func.body, target, functions, visiting);
                visiting.remove(callee.as_str());
                return reached;
            }
            false
        }
    }
}

fn expr_uses_var(expr: &Expr, target: &str) -> bool {
    match expr {
        Expr::Number(_) => false,
        Expr::Var(name) => name == target,
        Expr::Neg(inner) => expr_uses_var(inner, target),
        Expr::Binary(_, left, right) => {
            expr_uses_var(left, target) || expr_uses_var(right, target)
        }
        Expr::Call(_, args) => args.iter().any(|arg| expr_uses_var(arg, target)),
    }
}

fn validate_calls_in_expr<F>(expr: &Expr, check: F) -> CalcResult<()>
where
    F: Copy + Fn(&str, usize) -> CalcResult<()>,
{
    match expr {
        Expr::Number(_) | Expr::Var(_) => Ok(()),
        Expr::Neg(inner) => validate_calls_in_expr(inner, check),
        Expr::Binary(_, left, right) => {
            validate_calls_in_expr(left, check)?;
            validate_calls_in_expr(right, check)
        }
        Expr::Call(name, args) => {
            check(name, args.len())?;
            for arg in args {
                validate_calls_in_expr(arg, check)?;
            }
            Ok(())
        }
    }
}

fn validate_vars_in_expr<F>(expr: &Expr, check: F) -> CalcResult<()>
where
    F: Copy + Fn(&str) -> CalcResult<()>,
{
    match expr {
        Expr::Number(_) => Ok(()),
        Expr::Var(name) => check(name),
        Expr::Neg(inner) => validate_vars_in_expr(inner, check),
        Expr::Binary(_, left, right) => {
            validate_vars_in_expr(left, check)?;
            validate_vars_in_expr(right, check)
        }
        Expr::Call(_, args) => {
            for arg in args {
                validate_vars_in_expr(arg, check)?;
            }
            Ok(())
        }
    }
}

pub(crate) fn parse_expr(input: &str) -> CalcResult<Expr> {
    let mut parser = Parser { rest: input };
    let expr = parser.expression(0, 0)?;
    match parser.peek() {
        None => Ok(expr),
        Some(b',') => Err("Group digits in threes, e.g. 1,234.5".into()),
        Some(_) => Err("Expected an operator or the end of the expression".into()),
    }
}

struct Parser<'a> {
    rest: &'a str,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<u8> {
        self.rest = self.rest.trim_start();
        self.rest.bytes().next()
    }

    fn expression(&mut self, min_precedence: u8, depth: u8) -> CalcResult<Expr> {
        if depth == MAX_PARSE_DEPTH {
            return Err("Expression is nested too deeply".into());
        }
        let mut left = match self.peek() {
            Some(sign @ (b'+' | b'-')) => {
                self.rest = &self.rest[1..];
                let inner = self.expression(5, depth + 1)?;
                if sign == b'-' {
                    Expr::Neg(Box::new(inner))
                } else {
                    inner
                }
            }
            Some(b'(') => self.group(depth)?,
            Some(b'.' | b'0'..=b'9') => Expr::Number(self.number()?),
            Some(byte) if identifier_start(byte) => self.named_value(depth)?,
            _ => return Err("Expected a number, variable, or '('".into()),
        };

        while let Some(op_byte) = self.peek() {
            // Equal binding powers make ^ right-associative.
            let (op, precedence, right_precedence) = match op_byte {
                b'+' => (BinOp::Add, 1, 2),
                b'-' => (BinOp::Sub, 1, 2),
                b'*' => (BinOp::Mul, 3, 4),
                b'/' => (BinOp::Div, 3, 4),
                b'%' => (BinOp::Mod, 3, 4),
                b'^' => (BinOp::Pow, 6, 6),
                _ => break,
            };
            if precedence < min_precedence {
                break;
            }
            self.rest = &self.rest[1..];
            let right = self.expression(right_precedence, depth + 1)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn group(&mut self, depth: u8) -> CalcResult<Expr> {
        self.rest = &self.rest[1..];
        let expr = self.expression(0, depth + 1)?;
        self.rest = self.rest.trim_start();
        self.rest = self.rest.strip_prefix(')').ok_or("Expected ')'")?;
        Ok(expr)
    }

    fn named_value(&mut self, depth: u8) -> CalcResult<Expr> {
        let length = self
            .rest
            .bytes()
            .take_while(|&b| identifier_byte(b))
            .count();
        let (name, rest) = self.rest.split_at(length);
        self.rest = rest;
        if self.peek() != Some(b'(') {
            return Ok(Expr::Var(name.to_owned()));
        }
        self.rest = &self.rest[1..];
        let mut args = Vec::new();
        if self.peek() != Some(b')') {
            loop {
                args.push(self.expression(0, depth + 1)?);
                match self.peek() {
                    Some(b',') => {
                        self.rest = &self.rest[1..];
                    }
                    Some(b')') => break,
                    _ => return Err("Expected ',' or ')'".into()),
                }
            }
        }
        self.rest = self.rest.strip_prefix(')').ok_or("Expected ')'")?;
        Ok(Expr::Call(name.to_owned(), args))
    }

    fn number(&mut self) -> CalcResult<f64> {
        let start = self.rest;
        let initial_digits = self.skip_digits();
        // Results are shown as 1,234.5, so the same grouping is accepted back.
        // Only consume ',' when immediately followed by exactly 3 digits so function
        // argument commas like `hyp(3, 4)` or `hyp(3,4)` remain unambiguous.
        if (1..=3).contains(&initial_digits) {
            while let Some(group) = self.rest.strip_prefix(',') {
                let digits = group.bytes().take_while(u8::is_ascii_digit).count();
                if digits != 3 {
                    break;
                }
                self.rest = &group[3..];
            }
        }
        if let Some(rest) = self.rest.strip_prefix('.') {
            self.rest = rest;
            self.skip_digits();
        }
        if let Some(rest) = self.rest.strip_prefix(['e', 'E']) {
            self.rest = rest.strip_prefix(['+', '-']).unwrap_or(rest);
            self.skip_digits();
        }
        let literal = &start[..start.len() - self.rest.len()];
        finite(
            literal
                .replace(',', "")
                .parse()
                .map_err(|_| format!("Invalid number '{literal}'"))?,
        )
    }

    fn skip_digits(&mut self) -> usize {
        let length = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        self.rest = &self.rest[length..];
        length
    }
}

pub(crate) fn builtin_function(name: &str) -> Option<fn(f64) -> f64> {
    Some(match name {
        "sin" => f64::sin,
        "cos" => f64::cos,
        "tan" => f64::tan,
        "asin" => f64::asin,
        "acos" => f64::acos,
        "atan" => f64::atan,
        "sqrt" => f64::sqrt,
        "abs" => f64::abs,
        "ln" => f64::ln,
        "log" | "log10" => f64::log10,
        "exp" => f64::exp,
        "round" => f64::round,
        "floor" => f64::floor,
        "ceil" => f64::ceil,
        _ => return None,
    })
}

fn arity_error(name: &str, expected: usize, got: usize) -> String {
    let noun = if expected == 1 {
        "argument"
    } else {
        "arguments"
    };
    if expected > 1 && got > 0 && got < expected {
        format!(
            "Function '{name}' expects {expected} {noun}, got {got} (add a space after ',' to separate arguments)"
        )
    } else {
        format!("Function '{name}' expects {expected} {noun}, got {got}")
    }
}

fn is_reserved(name: &str) -> bool {
    matches!(name, "pi" | "e" | "ans")
}

fn is_valid_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(identifier_start) && bytes.all(identifier_byte)
}

fn identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn identifier_byte(byte: u8) -> bool {
    identifier_start(byte) || byte.is_ascii_digit()
}

fn finite(value: f64) -> CalcResult<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err("Result is not a finite real number".into())
    }
}

pub(crate) fn format_number(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let magnitude = value.abs();
    if !(1e-6..1e16).contains(&magnitude) {
        let scientific = format!("{value:.14e}");
        if let Some((mantissa, exponent)) = scientific.split_once('e') {
            return format!("{}e{exponent}", trim_fraction(mantissa));
        }
        return scientific;
    }

    let decimal = if magnitude.fract() == 0.0 || magnitude >= 1e14 {
        magnitude.to_string()
    } else {
        let decimals = (14 - magnitude.log10().floor() as i32) as usize;
        format!("{magnitude:.decimals$}")
    };
    let decimal = trim_fraction(&decimal);
    let (whole, fraction) = decimal.split_once('.').unwrap_or((decimal, ""));
    let mut grouped = String::new();
    if value.is_sign_negative() {
        grouped.push('-');
    }
    for (index, digit) in whole.chars().enumerate() {
        if index != 0 && (whole.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if !fraction.is_empty() {
        grouped.push('.');
        grouped.push_str(fraction);
    }
    grouped
}

fn trim_fraction(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview_val(calc: &Calculator, input: &str) -> CalcResult<f64> {
        match calc.preview(input)? {
            Outcome::Value(v) => Ok(v),
            other => Err(format!("Unexpected outcome: {other:?}")),
        }
    }

    fn submit_val(calc: &mut Calculator, input: &str) -> CalcResult<f64> {
        match calc.submit(input)? {
            Outcome::Value(v) => Ok(v),
            other => Err(format!("Unexpected outcome: {other:?}")),
        }
    }

    #[test]
    fn evaluates_arithmetic_and_scientific_functions() {
        let calc = Calculator::default();
        for (input, expected) in [
            ("2 + 3 * (4 - 1)^2", 29.0),
            ("2^3^2 - -2^2", 516.0),
            ("2^-3 + 16 / 4 % 3", 1.125),
            ("-17 % 5", 3.0),
            ("sqrt(81) + sin(pi/2) + cos(0) + tan(0)", 11.0),
            ("1.5e-2 + .25", 0.265),
        ] {
            assert!(
                (preview_val(&calc, input).unwrap() - expected).abs() < 1e-12,
                "{input}"
            );
        }
    }

    #[test]
    fn accepts_digit_grouping_only_in_threes() {
        let calc = Calculator::default();
        assert_eq!(preview_val(&calc, "1,234.5 + 1,000,000"), Ok(1_001_234.5));
        for input in ["3,5", "1,2345", "1,,234", "1,234,", "1.5,000", "1234,567"] {
            assert!(calc.preview(input).is_err(), "{input}");
        }
    }

    #[test]
    fn degree_mode_converts_only_trig_inputs_and_inverse_trig_results() {
        let calc = Calculator {
            degrees: true,
            ..Default::default()
        };
        for (input, expected) in [
            ("sin(30)", 0.5),
            ("cos(60)", 0.5),
            ("tan(45)", 1.0),
            ("asin(0.5)", 30.0),
            ("acos(0.5)", 60.0),
            ("atan(1)", 45.0),
            ("sqrt(81) + pi", 9.0 + PI),
        ] {
            assert!(
                (preview_val(&calc, input).unwrap() - expected).abs() < 1e-12,
                "{input}"
            );
        }
    }

    #[test]
    fn trig_is_exact_where_binary_pi_is_not() {
        let mut calc = Calculator::default();
        for input in ["sin(pi)", "cos(pi/2)", "tan(pi)", "sin(1000*pi)"] {
            assert_eq!(preview_val(&calc, input), Ok(0.0), "{input}");
        }
        assert_eq!(preview_val(&calc, "sin(1e-20)"), Ok(1e-20));
        assert_eq!(preview_val(&calc, "sin(1e16)"), Ok(1e16_f64.sin()));
        assert!(calc.preview("tan(pi/2)").is_err());
        calc.degrees = true;
        for input in ["sin(180)", "cos(90)", "cos(270)", "tan(360)"] {
            assert_eq!(preview_val(&calc, input), Ok(0.0), "{input}");
        }
        assert!(calc.preview("tan(90)").is_err());
    }

    #[test]
    fn only_successful_submissions_update_variables_and_ans() {
        let mut calc = Calculator::default();
        assert_eq!(preview_val(&calc, "x = 54"), Ok(54.0));
        assert!(calc.preview("x + ans").is_err());
        assert_eq!(submit_val(&mut calc, "x = 54"), Ok(54.0));
        for input in [
            "x = 1 / 0",
            "x = sqrt(-1)",
            "pi = 2",
            "x = 3 4",
            "x = y = 2",
        ] {
            assert!(calc.submit(input).is_err(), "{input}");
        }
        assert_eq!(preview_val(&calc, "x + ans"), Ok(108.0));
        assert_eq!(submit_val(&mut calc, "x = x + 1"), Ok(55.0));
        assert_eq!(
            calc.values().collect::<Vec<_>>(),
            [("ans", 55.0), ("x", 55.0)]
        );
        assert!(calc.preview(&"(".repeat(1_000)).is_err());
    }

    #[test]
    fn defines_calls_and_deletes_user_functions() {
        let mut calc = Calculator::default();
        assert_eq!(submit_val(&mut calc, "x = 100"), Ok(100.0));
        assert_eq!(submit_val(&mut calc, "m = 3"), Ok(3.0));

        assert_eq!(
            calc.submit(":def f(x) = m * x + 1"),
            Ok(Outcome::DefinedFn {
                signature: "f(x)".into(),
                source: "m * x + 1".into(),
            })
        );
        // Parameter x shadows session variable x without modifying it, while m resolves dynamically.
        assert_eq!(submit_val(&mut calc, "f(5)"), Ok(16.0));
        assert_eq!(preview_val(&calc, "x"), Ok(100.0));
        assert_eq!(submit_val(&mut calc, "m = 10"), Ok(10.0));
        assert_eq!(preview_val(&calc, "f(5)"), Ok(51.0));

        // Multi-argument calls work with and without spaces and with grouped numbers.
        calc.submit(":def hyp(a, b) = sqrt(a^2 + b^2)").unwrap();
        assert_eq!(preview_val(&calc, "hyp(3, 4)"), Ok(5.0));
        assert_eq!(preview_val(&calc, "hyp(3,4)"), Ok(5.0));
        assert_eq!(preview_val(&calc, "hyp(3,000, 4,000)"), Ok(5_000.0));
        assert_eq!(preview_val(&calc, "hyp(3, 400)"), Ok((9.0_f64 + 160_000.0).sqrt()));

        // Nested user function calls.
        calc.submit(":def g(x) = f(x) + 2").unwrap();
        assert_eq!(preview_val(&calc, "g(5)"), Ok(53.0));

        // Degree mode applies inside user functions.
        calc.submit(":def s(a) = sin(a)").unwrap();
        calc.degrees = true;
        assert_eq!(preview_val(&calc, "s(90)"), Ok(1.0));

        // Delete function and variable.
        assert_eq!(
            calc.submit(":del f"),
            Ok(Outcome::Deleted {
                name: "f".into(),
                is_function: true,
            })
        );
        assert!(calc.preview("f(5)").is_err());
        assert!(calc.preview("g(5)").is_err());
        assert_eq!(
            calc.submit(":del m"),
            Ok(Outcome::Deleted {
                name: "m".into(),
                is_function: false,
            })
        );
        assert!(calc.preview("m").is_err());
    }

    #[test]
    fn rejects_invalid_and_recursive_function_definitions() {
        let mut calc = Calculator::default();
        for bad in [
            "f(x) = x^2",
            ":def sin(x) = x",
            ":def pi(x) = x",
            ":def f(pi) = 1",
            ":def f(x, x) = x",
            ":def f(x) = ans + x",
            ":def f(x) = f(x)",
            ":def f(x) = unknown(x)",
            ":def f(x) = sin(x, 2)",
            ":def f(x) =",
            ":del sin",
            ":del nope",
        ] {
            assert!(calc.submit(bad).is_err(), "{bad}");
        }

        // Mutual recursion check.
        calc.submit(":def a(x) = x + 1").unwrap();
        calc.submit(":def b(x) = a(x) * 2").unwrap();
        assert!(calc.submit(":def a(x) = b(x)").is_err());
        // Original a(x) remains intact.
        assert_eq!(preview_val(&calc, "a(4)"), Ok(5.0));
    }

    #[test]
    fn parses_plot_commands_multi_curve_and_ranges() {
        let mut calc = Calculator::default();
        calc.submit(":def sq(t) = t^2").unwrap();
        calc.submit(":def add(a, b) = a + b").unwrap();

        match calc.submit(":plot sin(x); sq; x/2 [-2*pi..2*pi] [-5..5]") {
            Ok(Outcome::Plot(spec)) => {
                assert_eq!(spec.curves.len(), 3);
                assert_eq!(spec.curves[0].label, "sin(x)");
                assert_eq!(spec.curves[1].label, "sq(x)");
                assert_eq!(spec.curves[2].label, "x/2");
                let [xmin, xmax] = spec.x_bounds.unwrap();
                assert!((xmin - (-2.0 * PI)).abs() < 1e-12);
                assert!((xmax - (2.0 * PI)).abs() < 1e-12);
                assert_eq!(spec.y_bounds, Some([-5.0, 5.0]));
            }
            other => panic!("Unexpected: {other:?}"),
        }

        assert_eq!(calc.submit(":plot clear"), Ok(Outcome::ClearPlot));

        for bad in [
            ":plot",
            ":plot sin(x);",
            ":plot ; cos(x)",
            ":plot sin(t)",
            ":plot add",
            ":plot sin(x) [5..1]",
            ":plot sin(x) [1..2] [3..4] [5..6]",
            ":plot [0..1] sin(x)",
        ] {
            assert!(calc.submit(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_mode_graph_and_quit_commands() {
        let mut calc = Calculator::default();
        assert!(!calc.degrees);
        assert_eq!(calc.submit(":deg"), Ok(Outcome::SetDegrees(true)));
        assert!(calc.degrees);
        assert_eq!(preview_val(&calc, "sin(90)"), Ok(1.0));
        assert_eq!(calc.submit(":rad"), Ok(Outcome::SetDegrees(false)));
        assert!(!calc.degrees);
        assert_eq!(calc.submit(":graph"), Ok(Outcome::FocusGraph));
        assert_eq!(calc.submit(":graph hide"), Ok(Outcome::SetGraphVisible(false)));
        assert_eq!(calc.submit(":graph show"), Ok(Outcome::SetGraphVisible(true)));
        assert_eq!(calc.submit(":quit"), Ok(Outcome::Quit));
        for bad in [":deg 90", ":rad 1", ":graph sin(x)", ":quit now"] {
            assert!(calc.submit(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn autocompletes_commands_arguments_functions_and_variables() {
        let mut calc = Calculator::default();
        calc.submit("radius = 5").unwrap();
        calc.submit(":def hyp(a, b) = sqrt(a^2 + b^2)").unwrap();
        calc.submit(":def tau() = 2 * pi").unwrap();

        let inserts = |input: &str, cursor: usize| -> Option<(usize, Vec<String>)> {
            calc.complete(input, cursor)
                .map(|(start, list)| (start, list.into_iter().map(|c| c.insert).collect()))
        };

        // Empty input does not complete.
        assert_eq!(inserts("", 0), None);
        assert_eq!(inserts("2 + ", 4), None);
        assert_eq!(inserts("1e", 2), None);

        // Colon commands.
        assert_eq!(
            inserts(":d", 2),
            Some((0, vec![":def ".into(), ":deg".into(), ":del ".into()]))
        );
        assert_eq!(inserts(":p", 2), Some((0, vec![":plot ".into()])));
        assert_eq!(inserts(":g", 2), Some((0, vec![":graph".into()])));

        // :graph subcommands.
        assert_eq!(
            inserts(":graph ", 7),
            Some((7, vec!["hide".into(), "show".into()]))
        );
        assert_eq!(inserts(":graph s", 8), Some((7, vec!["show".into()])));

        // :del completes user functions and session variables only.
        assert_eq!(
            inserts(":del ", 5),
            Some((5, vec!["hyp".into(), "radius".into(), "tau".into()]))
        );

        // :plot completes `clear` on first token and math identifiers anywhere.
        assert_eq!(inserts(":plot cl", 8), Some((6, vec!["clear".into()])));
        assert_eq!(inserts(":plot sin(x); cl", 16), None);
        assert_eq!(inserts(":plot sin(x); hy", 16), Some((14, vec!["hyp(".into()])));

        // Expressions: built-ins, user functions (0-arg vs n-arg), variables, ans, constants.
        assert_eq!(inserts("2 * hy", 6), Some((4, vec!["hyp(".into()])));
        assert_eq!(
            inserts("ta", 2),
            Some((0, vec!["tan(".into(), "tau()".into()]))
        );
        assert_eq!(inserts("rad", 3), Some((0, vec!["radius".into()])));
        assert_eq!(inserts("an", 2), Some((0, vec!["ans".into()])));
        // Does not duplicate '(' when cursor precedes '('.
        assert_eq!(
            inserts("s(pi)", 1),
            Some((0, vec!["sin".into(), "sqrt".into()]))
        );
        // Does not complete in the middle of an identifier.
        assert_eq!(inserts("sin(x)", 1), None);

        // :def body completes local parameters and omits `ans`.
        assert_eq!(inserts(":def f(theta) = th", 18), Some((16, vec!["theta".into()])));
        assert_eq!(inserts(":def f(x) = an", 14), None);
        assert_eq!(inserts(":def f", 6), None);
    }

    #[test]
    fn formats_grouped_decimals_and_extreme_values() {
        for (value, expected) in [
            (132_312.231_23, "132,312.23123"),
            (1_234_567_890_123_456.5, "1,234,567,890,123,456.5"),
            (-100_000.0, "-100,000"),
            (0.1 + 0.2, "0.3"),
            (-0.0, "0"),
            (1e-20, "1e-20"),
            (1e25, "1e25"),
        ] {
            assert_eq!(format_number(value), expected);
        }
    }
}
