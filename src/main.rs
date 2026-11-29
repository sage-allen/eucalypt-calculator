mod calculator;
mod graph;
mod storage;

use std::collections::VecDeque;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use calculator::{Calculator, Completion, Outcome, PlotSpec, format_number};
use graph::GraphState;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Row, Table, Wrap};
use ratatui::{DefaultTerminal, Frame};

const HISTORY_LIMIT: usize = 200;
const INPUT_LIMIT: usize = 1024;
const WIND_STEP: Duration = Duration::from_millis(220);
/// Rows of glyphs over their paint keys (see `paint`). Lowercase keys are leaves, which sway.
type Art = [(&'static str, &'static str)];
#[rustfmt::skip]
const EUCALYPTUS: &Art = &[
    (r"                    .,;%&;,.  .,;%;,.",
     r"                    rreeeeee  eeaeerr"),
    (r"                 ,;%&@%*&%)&%;:;&%(%&);,",
     r"                 reebbafabeaeeaabbaaeeer"),
    (r"    .,;%&;,.    ;&%(*|%&@%\|)%&%/|%&\*%&%;",
     r"    rreeeeee    eaaafggbbccbaabbbcggdfaaer"),
    (r"  ,;%&(*&)%&;,  '%/|(\|%/|)\|(/|%&/|)\|(%'",
     r"  reaaafaaaaaa  acgbbcbbbcgggdccgccccgccad"),
    (r" ;&%/|%\|%(|\%;  '/|( '|\ |/ ')|\ |/ \|)'",
     r" raabgcgbcgcaaa  bccc bcc cg cccg gc bccc"),
    (r" '/|( \|/ |)\|'    |'  \|        /  '|  |'",
     r" bccc gcb cgcbd    cd  bT        T  ec  be"),
    (r"   |'  \|  '|  \\       |      // .,;%&;,.",
     r"   cd  gd  bd  WS       T      WS eeaceerr"),
    (r"                 \\    ||    // ,;%&(%*)%&;,",
     r"                 WS    WS    WS eebabafeager"),
    (r"                   \\  ||  //--;&%/*%\|%(|\%;",
     r"                   WS  WS  WTTSeaabfcbbcgbaaa"),
    (r"   .,;%;,.           \\||//    '/|( \|/ |)\|'",
     r"   rreeeea           WTTTTS    bcgb cgc ccgcd"),
    (r"  ;%&*/|)%;-._        ||:|       |'  \|  '|",
     r"  eaafaaaaaWTS        WTPS       bc  bc  bd"),
    (r"  '/| \|)\'   '-._    |!||",
     r"  bdc gdccc   WTTS    WSTS"),
    (r"    |' \|         '-._||;|",
     r"    ge bd         WTTTTTPS"),
    (r"                     |:||",
     r"                     WPTS"),
    (r"                     ||!|",
     r"                     WTSS"),
    (r"                    /|;||\",
     r"                    WTPTTS"),
    (r" .,_.-~'^`-.,_.,-~'/_||||_\^`-.,_.-~'^`-.,_.,.",
     r" HHEHEHHHHEHHEHHEHHWTTTTTTSHHEHHEHEHHHHEHHEHHH"),
];
#[rustfmt::skip]
const SAPLING: &Art = &[
    (r"       .,;%&;,. .,;%;,.",
     r"       rreeeeee eaeeerr"),
    (r"     ,;%&(%*)&%;&%(%&);,",
     r"     reaaaafaaaeaaaabbar"),
    (r"    ;&%/|%\|)%&/|%&\|%&;",
     r"    eaabggcbdcgacccccggb"),
    (r"    '/|( \|/ ')|\ |/ \|'",
     r"    bgcc ccg gccb gc cbd"),
    (r"      |' \\  |   //   '|",
     r"      bd WS  T   WS   ad"),
    (r"          \\ |  //",
     r"          WS T  WS"),
    (r"           \\||//",
     r"           WTTTTS"),
    (r"            |;||",
     r"            WPTS"),
    (r" .,_.-~'^`-/||||\-.,_.-~'^`",
     r" HHEHEHHHHEWTTTTSEHHEHEHHHH"),
];
#[rustfmt::skip]
const SPRIG: &Art = &[
    (r",;%&(*)%&;,_.--'",
     r"reabbfbbaerWTTTS"),
    (r"'/|( \|/ |)'",
     r"cgdb cgc cca"),
];

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    #[default]
    Editor,
    Graph,
}

struct HistoryEntry {
    input: String,
    output: String,
    is_command: bool,
}

struct CompletionState {
    start: usize,
    end: usize,
    candidates: Vec<Completion>,
    index: usize,
}

#[derive(Default)]
struct App {
    calculator: Calculator,
    functions_path: Option<PathBuf>,
    graph: Option<GraphState>,
    graph_visible: bool,
    focus: Focus,
    history: VecDeque<HistoryEntry>,
    input: String,
    cursor: usize,
    completion: Option<CompletionState>,
    recalled: Option<usize>,
    draft: String,
    error: Option<String>,
    show_help: bool,
    // Calculations scrolled back from the newest, and how many fit in the log.
    scroll: usize,
    page: usize,
}

impl App {
    fn load() -> Self {
        match storage::functions_path() {
            Some(path) => Self::with_functions_path(path),
            None => Self::default(),
        }
    }

    fn with_functions_path(path: PathBuf) -> Self {
        let loaded = storage::load_functions(&path);
        Self {
            calculator: Calculator::with_functions(loaded.functions),
            functions_path: Some(path),
            error: loaded.warning,
            ..Default::default()
        }
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        let started = Instant::now();
        loop {
            let elapsed = started.elapsed();
            let tick = (elapsed.as_millis() / WIND_STEP.as_millis()) as usize;
            terminal.draw(|frame| self.draw(frame, tick))?;

            let animating =
                self.history.is_empty() && !(self.graph.is_some() && self.graph_visible) && !self.show_help;
            if animating && !event::poll(WIND_STEP)? {
                continue;
            }
            if self.handle_event(event::read()?) {
                return Ok(());
            }
        }
    }

    fn handle_event(&mut self, event: Event) -> bool {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => return self.handle_key(key),
            Event::Paste(text) if !self.show_help && self.focus == Focus::Editor => {
                self.insert(&text)
            }
            _ => {}
        }
        false
    }

    fn handle_key(&mut self, key: KeyEvent) -> bool {
        // Windows reports AltGr as Ctrl+Alt, and AltGr types characters such as ^ on some layouts.
        let altgr = cfg!(windows)
            && key
                .modifiers
                .contains(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if key.modifiers.contains(KeyModifiers::CONTROL) && !altgr {
            return matches!(key.code, KeyCode::Char('c' | 'C' | 'q' | 'Q'));
        }
        let plain_or_shift = key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT;
        match key.code {
            KeyCode::Char('?') if plain_or_shift => {
                if key.kind == KeyEventKind::Press {
                    self.show_help = !self.show_help;
                }
                return false;
            }
            KeyCode::Esc if self.show_help => {
                self.show_help = false;
                return false;
            }
            _ if self.show_help => return false,
            _ => {}
        }

        if self.focus == Focus::Graph {
            self.handle_graph_key(key);
            return false;
        }

        match key.code {
            KeyCode::Tab => {
                if key.kind == KeyEventKind::Press {
                    self.autocomplete(false);
                }
            }
            KeyCode::BackTab => {
                if key.kind == KeyEventKind::Press {
                    self.autocomplete(true);
                }
            }
            KeyCode::Char(ch) if altgr || !key.modifiers.contains(KeyModifiers::ALT) => {
                self.insert(ch.encode_utf8(&mut [0; 4]));
            }
            KeyCode::Left => {
                self.cursor = self.cursor.saturating_sub(1);
                self.completion = None;
            }
            KeyCode::Right => {
                self.cursor = (self.cursor + 1).min(self.input.len());
                self.completion = None;
            }
            KeyCode::Home => {
                self.cursor = 0;
                self.completion = None;
            }
            KeyCode::End => {
                self.cursor = self.input.len();
                self.completion = None;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.input.remove(self.cursor);
                self.edited();
            }
            KeyCode::Delete if self.cursor < self.input.len() => {
                self.input.remove(self.cursor);
                self.edited();
            }
            KeyCode::Esc if key.kind == KeyEventKind::Press => self.clear(),
            KeyCode::Enter => return self.submit(),
            KeyCode::Up => self.recall(true),
            KeyCode::Down => self.recall(false),
            // Drawing the log clamps the scroll to its length.
            KeyCode::PageUp => self.scroll += self.page,
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(self.page),
            _ => {}
        }
        false
    }

    fn autocomplete(&mut self, reverse: bool) {
        if let Some(mut state) = self.completion.take() {
            let len = state.candidates.len();
            if len > 1 && state.end <= self.input.len() && self.cursor == state.end {
                let next = if reverse {
                    (state.index + len - 1) % len
                } else {
                    (state.index + 1) % len
                };
                if self.apply_completion(state.start, state.end, &state.candidates[next].insert) {
                    state.end = self.cursor;
                    state.index = next;
                    self.completion = Some(state);
                    return;
                }
            }
        }

        let Some((start, candidates)) = self.calculator.complete(&self.input, self.cursor) else {
            return;
        };
        let current = &self.input[start..self.cursor];
        if candidates.len() == 1 && candidates[0].insert == current {
            return;
        }
        let initial = if reverse {
            let last = candidates.len() - 1;
            if candidates.len() > 1 && candidates[last].insert == current {
                last - 1
            } else {
                last
            }
        } else if candidates.len() > 1 && candidates[0].insert == current {
            1
        } else {
            0
        };
        let end = self.cursor;
        if self.apply_completion(start, end, &candidates[initial].insert) && candidates.len() > 1 {
            self.completion = Some(CompletionState {
                start,
                end: self.cursor,
                candidates,
                index: initial,
            });
        }
    }

    fn apply_completion(&mut self, start: usize, end: usize, replacement: &str) -> bool {
        let new_len = self.input.len() - (end - start) + replacement.len();
        if new_len > INPUT_LIMIT {
            self.error = Some(format!("Expression limit: {INPUT_LIMIT} characters"));
            return false;
        }
        self.input.replace_range(start..end, replacement);
        self.cursor = start + replacement.len();
        self.recalled = None;
        self.draft.clear();
        self.error = None;
        true
    }

    fn handle_graph_key(&mut self, key: KeyEvent) {
        let Some(graph) = &mut self.graph else {
            self.focus = Focus::Editor;
            return;
        };
        let tracing = graph.trace.is_some();
        match key.code {
            KeyCode::Esc if key.kind == KeyEventKind::Press => {
                self.focus = Focus::Editor;
            }
            KeyCode::Left | KeyCode::Char('h' | 'H') => {
                if tracing {
                    graph.step_trace(-1.0);
                } else {
                    graph.pan_x(-0.1);
                }
            }
            KeyCode::Right | KeyCode::Char('l' | 'L') => {
                if tracing {
                    graph.step_trace(1.0);
                } else {
                    graph.pan_x(0.1);
                }
            }
            KeyCode::Up | KeyCode::Char('k' | 'K') => {
                if tracing {
                    graph.cycle_trace_curve(-1);
                } else {
                    graph.pan_y(0.1);
                }
            }
            KeyCode::Down | KeyCode::Char('j' | 'J') => {
                if tracing {
                    graph.cycle_trace_curve(1);
                } else {
                    graph.pan_y(-0.1);
                }
            }
            KeyCode::Char('+' | '=') => graph.zoom(0.8),
            KeyCode::Char('-' | '_') => graph.zoom(1.25),
            KeyCode::Char('t' | 'T') if key.kind == KeyEventKind::Press => graph.toggle_trace(),
            KeyCode::Char('a' | 'A') if key.kind == KeyEventKind::Press => graph.enable_auto_y(),
            KeyCode::Char('r' | 'R') if key.kind == KeyEventKind::Press => graph.reset(),
            KeyCode::Char('m' | 'M') if key.kind == KeyEventKind::Press => graph.cycle_marker(),
            KeyCode::Char('c' | 'C') if key.kind == KeyEventKind::Press => {
                self.graph = None;
                self.graph_visible = false;
                self.focus = Focus::Editor;
            }
            KeyCode::PageUp => self.scroll += self.page,
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(self.page),
            _ => {}
        }
    }

    fn insert(&mut self, text: &str) {
        let mut batch = String::new();
        for ch in text.chars() {
            match ch {
                '\u{03c0}' => batch.push_str("pi"),
                '\u{00d7}' => batch.push('*'),
                '\u{00f7}' => batch.push('/'),
                '\u{2212}' => batch.push('-'),
                '\n' | '\r' | '\t' => batch.push(' '),
                ' '..='~' => batch.push(ch),
                _ => {
                    self.error = Some("Unsupported character in expression".into());
                    return;
                }
            }
            if batch.len() + self.input.len() > INPUT_LIMIT {
                self.error = Some(format!("Expression limit: {INPUT_LIMIT} characters"));
                return;
            }
        }
        self.input.insert_str(self.cursor, &batch);
        self.cursor += batch.len();
        self.edited();
    }

    fn edited(&mut self) {
        self.completion = None;
        self.recalled = None;
        self.draft.clear();
        self.error = None;
    }

    fn clear(&mut self) {
        self.input.clear();
        self.cursor = 0;
        self.edited();
    }

    fn push_history(&mut self, input: &str, output: String, is_command: bool) {
        if self.history.len() == HISTORY_LIMIT {
            self.history.pop_front();
        }
        self.history.push_back(HistoryEntry {
            input: input.to_owned(),
            output,
            is_command,
        });
        self.scroll = 0;
    }

    fn save_functions(&mut self) {
        if let Some(path) = &self.functions_path
            && let Err(err) = storage::save_functions(path, self.calculator.functions())
        {
            self.error = Some(format!("Could not save functions: {err}"));
        }
    }

    fn submit(&mut self) -> bool {
        self.completion = None;
        let expression = self.input.trim().to_owned();
        if expression.is_empty() {
            return false;
        }
        match self.calculator.submit(&expression) {
            Ok(Outcome::Value(value)) => {
                self.push_history(&expression, format_number(value), false);
                self.clear();
            }
            Ok(Outcome::DefinedFn { signature, source }) => {
                self.push_history(&expression, format!("fn {signature} = {source}"), true);
                self.clear();
                self.save_functions();
            }
            Ok(Outcome::Deleted { name, is_function }) => {
                let kind = if is_function { "fn" } else { "var" };
                self.push_history(&expression, format!("deleted {kind} {name}"), true);
                self.clear();
                if is_function {
                    self.save_functions();
                }
            }
            Ok(Outcome::Plot(spec)) => {
                let summary = format_plot_summary(&spec);
                self.graph = Some(GraphState::from_spec(spec));
                self.graph_visible = true;
                self.push_history(&expression, format!("plotted {summary}"), true);
                self.clear();
            }
            Ok(Outcome::ClearPlot) => {
                self.graph = None;
                self.graph_visible = false;
                self.focus = Focus::Editor;
                self.push_history(&expression, "graph cleared".into(), true);
                self.clear();
            }
            Ok(Outcome::SetDegrees(_)) => {
                self.clear();
            }
            Ok(Outcome::FocusGraph) => {
                if self.graph.is_some() {
                    self.graph_visible = true;
                    self.focus = Focus::Graph;
                    self.clear();
                } else {
                    self.error = Some("No active graph; use :plot <expr> first".into());
                }
            }
            Ok(Outcome::SetGraphVisible(visible)) => {
                if self.graph.is_some() {
                    self.graph_visible = visible;
                    self.clear();
                } else {
                    self.error = Some("No active graph; use :plot <expr> first".into());
                }
            }
            Ok(Outcome::Quit) => return true,
            Err(error) => self.error = Some(error),
        }
        false
    }

    fn recall(&mut self, up: bool) {
        let len = self.history.len();
        let current = self.recalled.unwrap_or(len);
        let next = if up {
            current.saturating_sub(1)
        } else {
            (current + 1).min(len)
        };
        if current == next {
            return;
        }
        if current == len {
            self.draft = std::mem::take(&mut self.input);
        }
        self.recalled = (next < len).then_some(next);
        self.input = match self.history.get(next) {
            Some(entry) => entry.input.clone(),
            None => std::mem::take(&mut self.draft),
        };
        self.cursor = self.input.len();
        self.completion = None;
        self.error = None;
    }

    fn draw(&mut self, frame: &mut Frame<'_>, tick: usize) {
        let area = frame.area();
        if area.width < 24 || area.height < 10 {
            frame.render_widget("Resize or Ctrl+C quit", area);
            return;
        }
        let [workspace, editor] =
            Layout::vertical([Constraint::Min(4), Constraint::Length(4)]).areas(area);

        if area.width >= 72 {
            let [left, sidebar] =
                Layout::horizontal([Constraint::Min(44), Constraint::Length(28)]).areas(workspace);
            self.draw_left(frame, left, tick);
            self.draw_sidebar(frame, sidebar);
        } else {
            self.draw_left(frame, workspace, tick);
        }

        self.draw_editor(frame, editor);
        if self.show_help {
            draw_help(frame);
        }
    }

    fn draw_left(&mut self, frame: &mut Frame<'_>, area: Rect, tick: usize) {
        if self.graph_visible
            && let Some(graph) = &mut self.graph
        {
            let graph_focused = self.focus == Focus::Graph;
            if area.height >= 10 {
                let [graph_area, log_area] =
                    Layout::vertical([Constraint::Percentage(60), Constraint::Min(4)]).areas(area);
                graph.draw(frame, graph_area, &self.calculator, graph_focused);
                self.draw_log(frame, log_area, tick);
            } else {
                graph.draw(frame, area, &self.calculator, graph_focused);
            }
        } else {
            self.draw_log(frame, area, tick);
        }
    }

    fn draw_sidebar(&self, frame: &mut Frame<'_>, area: Rect) {
        let [variables, functions] =
            Layout::vertical([Constraint::Fill(1), Constraint::Fill(1)]).areas(area);

        let var_block = panel("Variables", false);
        let var_inner = var_block.inner(variables);
        frame.render_widget(var_block, variables);
        let var_lines: Vec<_> = self
            .calculator
            .values()
            .take(usize::from(var_inner.height))
            .map(|(name, value)| {
                Line::from(vec![
                    Span::raw(name).light_green(),
                    Span::raw(format!(" = {}", format_number(value))),
                ])
            })
            .collect();
        if !var_lines.is_empty() {
            frame.render_widget(
                Paragraph::new(var_lines).wrap(Wrap { trim: false }),
                var_inner,
            );
        }

        let fn_block = panel("Functions", false);
        let fn_inner = fn_block.inner(functions);
        frame.render_widget(fn_block, functions);
        let fn_lines: Vec<_> = self
            .calculator
            .functions()
            .iter()
            .take(usize::from(fn_inner.height))
            .map(|(name, func)| {
                Line::from(vec![
                    Span::raw(func.signature(name)).light_cyan(),
                    Span::raw(format!(" = {}", func.source)),
                ])
            })
            .collect();
        if !fn_lines.is_empty() {
            frame.render_widget(Paragraph::new(fn_lines).wrap(Wrap { trim: false }), fn_inner);
        }
    }

    fn draw_log(&mut self, frame: &mut Frame<'_>, area: Rect, tick: usize) {
        // Inside the border, each calculation takes two rows.
        let len = self.history.len();
        self.page = usize::from(area.height.saturating_sub(2) / 2);
        self.scroll = self.scroll.min(len.saturating_sub(self.page));
        let first = len.saturating_sub(self.page + self.scroll);
        let title = if len > self.page && self.page > 0 {
            let last = first + self.page;
            format!("Calculations {}-{last} of {len}", first + 1)
        } else {
            "Calculations".into()
        };
        let block = panel(&title, false);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if self.history.is_empty() {
            let size = |art: &Art| {
                let width = art
                    .iter()
                    .map(|(glyphs, _)| glyphs.len())
                    .max()
                    .unwrap_or(0);
                (width as u16, art.len() as u16)
            };
            let art = [EUCALYPTUS, SAPLING]
                .into_iter()
                .find(|art| {
                    let (width, height) = size(art);
                    width <= inner.width && height <= inner.height
                })
                .unwrap_or(SPRIG);
            let (width, height) = size(art);
            let tree = inner.centered(Constraint::Length(width), Constraint::Length(height));
            let lines = art.iter().enumerate().map(|(y, (glyphs, keys))| {
                let cells = glyphs.chars().zip(keys.chars()).enumerate();
                Line::from_iter(cells.map(|(x, (glyph, key))| {
                    let glyph = if key.is_ascii_lowercase() {
                        sway(glyph, tick + x / 4 + y / 2)
                    } else {
                        glyph
                    };
                    Span::styled(glyph.to_string(), paint(key))
                }))
            });
            frame.render_widget(Paragraph::new(lines.collect::<Vec<_>>()), tree);
            return;
        }
        let lines = self
            .history
            .iter()
            .skip(first)
            .take(self.page)
            .flat_map(|entry| {
                let result_line = if entry.is_command {
                    Line::from(entry.output.as_str()).light_cyan()
                } else {
                    Line::from(format!("= {}", entry.output)).light_green()
                };
                [Line::from(entry.input.as_str()).dim(), result_line]
            })
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn draw_editor(&self, frame: &mut Frame<'_>, area: Rect) {
        let title = if self.calculator.degrees {
            "Expression (degrees)"
        } else {
            "Expression (radians)"
        };
        let focused = self.focus == Focus::Editor;
        let block = panel(title, focused);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        // The editor stores only ASCII, so byte offsets are also terminal columns.
        let offset = (self.cursor + 1).saturating_sub(usize::from(inner.width) - 2);
        let expression = Line::from(vec![
            Span::raw("> ").light_green(),
            Span::raw(&self.input[offset..]),
        ]);
        let preview = if let Some(error) = &self.error {
            Line::from(format!("! {error}")).light_red()
        } else if let Some(completion) = &self.completion {
            format_completions(completion, usize::from(inner.width))
        } else if self.input.trim().is_empty() {
            Line::default()
        } else {
            match self.calculator.preview(&self.input) {
                Ok(Outcome::Value(value)) => {
                    Line::from(format!("= {}", format_number(value))).light_green()
                }
                Ok(Outcome::DefinedFn { signature, source }) => {
                    Line::from(format!("fn {signature} = {source}")).light_cyan()
                }
                Ok(Outcome::Deleted { name, is_function }) => {
                    let kind = if is_function { "fn" } else { "var" };
                    Line::from(format!("delete {kind} {name}")).light_cyan()
                }
                Ok(Outcome::Plot(spec)) => {
                    Line::from(format!("plot {}", format_plot_summary(&spec))).light_cyan()
                }
                Ok(Outcome::ClearPlot) => Line::from("clear graph").light_cyan(),
                Ok(Outcome::SetDegrees(true)) => Line::from("angle: degrees").light_cyan(),
                Ok(Outcome::SetDegrees(false)) => Line::from("angle: radians").light_cyan(),
                Ok(Outcome::FocusGraph) => {
                    if self.graph.is_some() {
                        Line::from("focus graph").light_cyan()
                    } else {
                        Line::default()
                    }
                }
                Ok(Outcome::SetGraphVisible(visible)) => {
                    if self.graph.is_some() {
                        let label = if visible { "show graph" } else { "hide graph" };
                        Line::from(label).light_cyan()
                    } else {
                        Line::default()
                    }
                }
                Ok(Outcome::Quit) => Line::from("quit").light_cyan(),
                Err(_) => Line::default(),
            }
        };
        frame.render_widget(Paragraph::new(vec![expression, preview]), inner);
        if !self.show_help && focused {
            frame.set_cursor_position((inner.x + 2 + (self.cursor - offset) as u16, inner.y));
        }
    }
}

fn format_completions(completion: &CompletionState, width: usize) -> Line<'static> {
    if width < 4 || completion.candidates.is_empty() {
        return Line::default();
    }
    let labels: Vec<&str> = completion
        .candidates
        .iter()
        .map(|c| c.label.as_str())
        .collect();
    let active = completion.index;

    let mut first = 0;
    while first < active {
        let right_reserve = if active + 1 < labels.len() { 2 } else { 0 };
        let span_len: usize = labels[first..=active]
            .iter()
            .enumerate()
            .map(|(i, s)| s.len() + if i > 0 { 2 } else { 0 })
            .sum();
        if 2 + span_len + right_reserve <= width {
            break;
        }
        first += 1;
    }

    let mut spans = Vec::new();
    let mut used = 2;
    spans.push(if first > 0 {
        Span::raw("< ").dim()
    } else {
        Span::raw("  ")
    });

    let mut last = first;
    for (idx, label) in labels.iter().enumerate().skip(first) {
        let sep = if idx > first { 2 } else { 0 };
        let right_reserve = if idx + 1 < labels.len() { 2 } else { 0 };
        if idx > active && used + sep + label.len() + right_reserve > width {
            break;
        }
        if sep > 0 {
            spans.push(Span::raw("  "));
            used += sep;
        }
        let style = if idx == active {
            Style::new().black().on_light_green().bold()
        } else {
            Style::new().gray()
        };
        spans.push(Span::styled((*label).to_owned(), style));
        used += label.len();
        last = idx + 1;
    }
    if last < labels.len() && used + 2 <= width {
        spans.push(Span::raw(" >").dim());
    }
    Line::from(spans)
}

fn format_plot_summary(spec: &PlotSpec) -> String {
    let curves = spec
        .curves
        .iter()
        .map(|curve| curve.label.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    match (spec.x_bounds, spec.y_bounds) {
        (Some([x0, x1]), Some([y0, y1])) => format!(
            "{curves} [{}..{}] [{}..{}]",
            format_number(x0),
            format_number(x1),
            format_number(y0),
            format_number(y1)
        ),
        (Some([x0, x1]), None) => {
            format!("{curves} [{}..{}]", format_number(x0), format_number(x1))
        }
        _ => curves,
    }
}

fn paint(key: char) -> Color {
    Color::Indexed(match key {
        // Leaves from sunlit to shaded, then blue-grey, new growth and blossom.
        'e' => 150,
        'a' => 114,
        'b' => 71,
        'c' => 65,
        'd' => 29,
        'g' => 109,
        'r' => 173,
        'f' => 204,
        // Bark from sunlit to shaded, then a peeling patch.
        'W' => 187,
        'T' => 180,
        'S' => 137,
        'P' => 174,
        // Red earth and dry grass.
        'E' => 166,
        _ => 143,
    })
}

/// A gust leans a leaf one step along `/(|)\`, then it swings back the other way.
fn sway(leaf: char, phase: usize) -> char {
    const LEAN: &str = r"/(|)\";
    const GUST: [isize; 6] = [0, -1, -1, 0, 1, 0];
    match LEAN.find(leaf) {
        Some(lean) => {
            let gust = GUST[phase % GUST.len()];
            LEAN.as_bytes()[lean.saturating_add_signed(gust).min(LEAN.len() - 1)] as char
        }
        None => leaf,
    }
}

fn draw_help(frame: &mut Frame<'_>) {
    enum HelpRow {
        Section(&'static str),
        Item(&'static str, &'static str),
    }
    let items = [
        HelpRow::Section("Editor"),
        HelpRow::Item("Enter", "Evaluate / run command"),
        HelpRow::Item("Tab / Shift+Tab", "Autocomplete / previous match"),
        HelpRow::Item("Up / Down", "Recall history"),
        HelpRow::Item("PgUp / PgDn", "Scroll calculations"),
        HelpRow::Item("Left / Right", "Move cursor (Home/End)"),
        HelpRow::Item("Esc / Ctrl+C", "Clear input / quit"),
        HelpRow::Section("Commands"),
        HelpRow::Item(":def f(x)=...", "Save persistent function"),
        HelpRow::Item(":del name", "Delete function or variable"),
        HelpRow::Item(":plot a; b", "Plot curves ([x..] [y..] opt.)"),
        HelpRow::Item(":plot clear", "Close graph"),
        HelpRow::Item(":graph", "Focus graph (Esc leaves)"),
        HelpRow::Item(":graph show|hide", "Show or hide graph"),
        HelpRow::Item(":deg / :rad", "Switch degrees / radians"),
        HelpRow::Item(":quit", "Quit (or Ctrl+C / Ctrl+Q)"),
        HelpRow::Section("Graph (:graph)"),
        HelpRow::Item("Arrows / hjkl", "Pan (or step trace / curve)"),
        HelpRow::Item("+ / -", "Zoom in / out"),
        HelpRow::Item("t / a / r", "Trace / auto-Y / reset"),
        HelpRow::Item("m / c", "Cycle marker / close graph"),
    ];
    let popup = frame.area().centered(
        Constraint::Max(54),
        Constraint::Max(items.len() as u16 + 2),
    );
    let rows = items.into_iter().map(|row| match row {
        HelpRow::Section(title) => Row::new([Span::raw(title).light_cyan().bold(), Span::raw("")]),
        HelpRow::Item(key, action) => {
            Row::new([Span::raw(key).light_green(), Span::raw(action)])
        }
    });
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Table::new(rows, [Constraint::Length(17), Constraint::Fill(1)])
            .block(panel("Help - ? or Esc closes", true)),
        popup,
    );
}

fn panel(title: &str, active: bool) -> Block<'static> {
    let (border, text) = if active {
        let green = Style::new().green().bold();
        (green, green)
    } else {
        (Style::new().dark_gray(), Style::new().gray())
    };
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border)
        .title(Line::styled(format!(" {title} "), text))
}

fn main() -> io::Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("eucalypt needs an interactive terminal"));
    }
    let result = ratatui::try_init().and_then(|mut terminal| {
        // Older Windows consoles may not support bracketed paste.
        let bracketed_paste = execute!(terminal.backend_mut(), EnableBracketedPaste).is_ok();
        let result = App::load().run(&mut terminal);
        if bracketed_paste {
            result.and(execute!(terminal.backend_mut(), DisableBracketedPaste))
        } else {
            result
        }
    });
    result.and(ratatui::try_restore())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn unique_functions_file() -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("eucalypt-app-test-{}-{id}", std::process::id()))
            .join("functions.euc")
    }

    #[test]
    fn recalls_history_without_losing_the_draft() {
        let mut app = App::default();
        app.insert("x = 54");
        app.submit();
        app.insert("x \u{00d7} 2");
        app.recall(true);
        assert_eq!(app.input, "x = 54");
        app.recall(false);
        assert_eq!(app.input, "x * 2");
        app.handle_key(KeyEvent::from(KeyCode::Left));
        app.handle_key(KeyEvent::from(KeyCode::Delete));
        app.insert("3");
        app.submit();
        assert_eq!(app.history.back().unwrap().output, "162");
        assert!(app.input.is_empty());
    }

    #[test]
    fn deg_and_rad_commands_switch_angle_unit_and_leave_every_letter_typeable() {
        let mut app = App::default();
        app.insert(":deg");
        assert!(!app.submit());
        assert!(app.calculator.degrees);
        assert!(app.history.is_empty());

        app.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT));
        app.insert(" = acos(0)");
        assert_eq!(app.calculator.preview(&app.input), Ok(Outcome::Value(90.0)));
        assert!(!app.submit());
        assert_eq!(app.history.back().unwrap().output, "90");

        app.insert(":rad");
        assert!(!app.submit());
        assert!(!app.calculator.degrees);
        app.recall(true);
        assert_eq!(
            app.calculator.preview(&app.input),
            Ok(Outcome::Value(std::f64::consts::FRAC_PI_2))
        );
        assert_eq!(app.calculator.preview("A"), Ok(Outcome::Value(90.0)));
    }

    #[test]
    fn page_keys_scroll_the_log_and_a_new_result_returns_to_the_end() {
        let mut app = App::default();
        let mut terminal = Terminal::new(TestBackend::new(30, 12)).unwrap();
        let mut screen = |app: &mut App| {
            terminal.draw(|frame| app.draw(frame, 0)).unwrap();
            terminal.backend().to_string()
        };
        for n in 1..=7 {
            app.insert(&n.to_string());
            app.submit();
        }
        assert!(screen(&mut app).contains("5-7 of 7"));
        for _ in 0..3 {
            app.handle_key(KeyCode::PageUp.into());
            screen(&mut app);
        }
        assert!(screen(&mut app).contains("1-3 of 7"));
        app.handle_key(KeyCode::PageDown.into());
        assert!(screen(&mut app).contains("4-6 of 7"));
        app.insert("8");
        app.submit();
        assert!(screen(&mut app).contains("6-8 of 8"));
    }

    #[test]
    fn help_captures_keys_and_paste_but_allows_quit() {
        let mut app = App::default();
        app.insert("1+2");
        app.handle_key(KeyCode::Left.into());
        let quit = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        for close in [KeyCode::Char('?'), KeyCode::Esc] {
            app.handle_key(KeyCode::Char('?').into());
            app.handle_key(KeyCode::Enter.into());
            app.handle_key(KeyCode::Tab.into());
            app.handle_event(Event::Paste("8".into()));
            assert!(app.show_help && app.handle_key(quit));
            app.handle_key(close.into());
            assert!(!app.show_help && !app.calculator.degrees);
            assert!(app.history.is_empty());
            assert_eq!((&*app.input, app.cursor), ("1+2", 2));
        }
        assert!(app.handle_key(quit));
    }

    #[test]
    fn altgr_types_a_character_where_windows_reports_it_as_ctrl_alt() {
        let mut app = App::default();
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        assert!(!app.handle_key(KeyEvent::new(KeyCode::Char('^'), altgr)));
        assert_eq!(app.input, if cfg!(windows) { "^" } else { "" });
    }

    #[test]
    fn no_hints_rendered_outside_help_menu() {
        let mut app = App::default();
        let mut terminal = Terminal::new(TestBackend::new(90, 24)).unwrap();
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
        let rendered = terminal.backend().to_string();
        assert!(!rendered.contains("PgUp/PgDn"));
        assert!(!rendered.contains("sqrt(81)"));
        assert!(!rendered.contains("Try x = 54"));

        // Hints appear when help is opened.
        app.handle_key(KeyCode::Char('?').into());
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
        let help_screen = terminal.backend().to_string();
        assert!(help_screen.contains(":def"));
        assert!(help_screen.contains(":plot"));
        assert!(help_screen.contains(":del"));
        assert!(help_screen.contains(":deg"));
        assert!(help_screen.contains(":graph"));
        assert!(help_screen.contains(":quit"));
    }

    #[test]
    fn persists_defined_functions_between_sessions_and_renders_sidebar() {
        let path = unique_functions_file();
        {
            let mut app = App::with_functions_path(path.clone());
            app.insert(":def f(x) = x^2 + 1");
            app.submit();
            assert!(app.error.is_none());
        }

        let mut app = App::with_functions_path(path.clone());
        assert!(app.error.is_none());
        app.insert("f(4)");
        app.submit();
        assert_eq!(app.history.back().unwrap().output, "17");

        let mut terminal = Terminal::new(TestBackend::new(90, 24)).unwrap();
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
        let screen = terminal.backend().to_string();
        assert!(screen.contains("Functions"));
        assert!(screen.contains("f(x) = x^2 + 1"));

        app.insert(":del f");
        app.submit();
        let reloaded = App::with_functions_path(path.clone());
        assert!(reloaded.calculator.functions().is_empty());

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn graph_splits_above_calculations_and_handles_show_hide_focus_and_quit() {
        let mut app = App::default();
        // :graph and :graph show/hide before any plot surface an error and stay in editor.
        for cmd in [":graph", ":graph show", ":graph hide"] {
            app.insert(cmd);
            assert!(!app.submit());
            assert!(app.error.is_some(), "{cmd}");
            assert_eq!(app.focus, Focus::Editor);
            app.clear();
        }

        app.insert(":plot sin(x); cos(x)");
        assert!(!app.submit());
        assert!(app.graph.is_some() && app.graph_visible);
        assert_eq!(app.focus, Focus::Editor);

        let mut terminal = Terminal::new(TestBackend::new(90, 24)).unwrap();
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
        let screen = terminal.backend().to_string();
        let graph_pos = screen.find("Graph:").expect("graph title");
        let calc_pos = screen.find("Calculations").expect("calculations title");
        assert!(graph_pos < calc_pos, "graph should appear above calculations");

        // :graph hide hides the graph while preserving state, and :graph show brings it back.
        app.insert(":graph hide");
        assert!(!app.submit());
        assert!(!app.graph_visible);
        assert_eq!(app.focus, Focus::Editor);
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
        assert!(!terminal.backend().to_string().contains("Graph:"));

        app.insert(":graph show");
        assert!(!app.submit());
        assert!(app.graph_visible);
        assert_eq!(app.focus, Focus::Editor);
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
        assert!(terminal.backend().to_string().contains("Graph:"));

        // :graph unhides and focuses graph, and keys manipulate graph instead of editor.
        app.insert(":graph hide");
        assert!(!app.submit());
        assert!(!app.graph_visible);
        app.insert(":graph");
        assert!(!app.submit());
        assert!(app.graph_visible);
        assert_eq!(app.focus, Focus::Graph);
        let before = app.graph.as_ref().unwrap().x_bounds;
        app.handle_key(KeyCode::Char('+').into());
        assert!(app.input.is_empty());
        let after = app.graph.as_ref().unwrap().x_bounds;
        assert!((after[1] - after[0]) < (before[1] - before[0]));

        // Trace mode renders coordinates in the graph title.
        app.handle_key(KeyCode::Char('t').into());
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
        let traced = terminal.backend().to_string();
        assert!(traced.contains("x = 0"));

        // Esc unfocuses while keeping graph visible.
        app.handle_key(KeyCode::Esc.into());
        assert_eq!(app.focus, Focus::Editor);
        assert!(app.graph_visible);

        // :plot clear removes the graph.
        app.insert(":plot clear");
        assert!(!app.submit());
        assert!(app.graph.is_none() && !app.graph_visible);

        // :quit exits via Enter.
        app.insert(":quit");
        assert!(app.handle_key(KeyCode::Enter.into()));
    }

    #[test]
    fn tab_autocompletes_commands_subcommands_functions_and_cycles_matches() {
        let mut app = App::default();
        app.insert("radius = 5");
        app.submit();
        app.insert(":def hyp(a, b) = sqrt(a^2 + b^2)");
        app.submit();

        // Tab cycles through matching colon commands and Shift+Tab cycles backwards.
        app.insert(":d");
        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, ":def ");
        let mut terminal = Terminal::new(TestBackend::new(60, 14)).unwrap();
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
        let strip = terminal.backend().to_string();
        assert!(strip.contains(":def") && strip.contains(":deg") && strip.contains(":del"));

        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, ":deg");
        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, ":del ");
        app.handle_key(KeyCode::BackTab.into());
        assert_eq!(app.input, ":deg");
        app.handle_key(KeyCode::Enter.into());
        assert!(app.calculator.degrees);
        assert!(app.completion.is_none());

        // Single command completion (:g -> :graph) followed by space + Tab completes hide/show.
        app.insert(":g");
        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, ":graph");
        assert!(app.completion.is_none());
        app.insert(" ");
        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, ":graph hide");
        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, ":graph show");
        app.clear();

        // Unique function and variable completions work inside expressions.
        app.insert("2 * hy");
        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, "2 * hyp(");
        app.insert("3, 4) + rad");
        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, "2 * hyp(3, 4) + radius");
        app.submit();
        assert_eq!(app.history.back().unwrap().output, "15");

        // Exact prefix match skips straight to the next candidate on Tab (e -> exp().
        app.insert("e");
        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, "exp(");
        app.handle_key(KeyCode::Tab.into());
        assert_eq!(app.input, "e");
    }

    #[test]
    fn renders_graph_and_help_cleanly_at_minimum_terminal_size() {
        let mut app = App::default();
        app.insert(":plot 1/x; tan(x)");
        app.submit();
        let mut terminal = Terminal::new(TestBackend::new(24, 10)).unwrap();
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
        app.handle_key(KeyCode::Char('?').into());
        terminal.draw(|frame| app.draw(frame, 0)).unwrap();
    }

    #[test]
    fn tree_art_is_fully_painted_and_only_leaves_sway() {
        for (glyphs, keys) in [EUCALYPTUS, SAPLING, SPRIG].into_iter().flatten() {
            assert_eq!(glyphs.len(), keys.len(), "{glyphs}");
        }
        let frames = |leaf| (0..6).map(|phase| sway(leaf, phase)).collect::<String>();
        assert_eq!(frames('|'), "|((|)|");
        assert_eq!(frames('/'), "////(/");
        assert_eq!(frames('%'), "%%%%%%");
    }
}
