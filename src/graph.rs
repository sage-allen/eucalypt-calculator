use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style, Stylize};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Block, BorderType, Chart, Dataset, GraphType};

use crate::calculator::{Calculator, PlotCurve, PlotSpec, format_number};

const DEFAULT_X_BOUNDS: [f64; 2] = [-10.0, 10.0];
const DEFAULT_Y_BOUNDS: [f64; 2] = [-10.0, 10.0];
const MIN_SPAN: f64 = 1e-9;
const MAX_SPAN: f64 = 1e100;

const CURVE_COLORS: [Color; 6] = [
    Color::LightGreen,
    Color::LightCyan,
    Color::LightYellow,
    Color::LightMagenta,
    Color::LightRed,
    Color::LightBlue,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlotMarker {
    Braille,
    HalfBlock,
    Dot,
}

impl PlotMarker {
    fn next(self) -> Self {
        match self {
            Self::Braille => Self::HalfBlock,
            Self::HalfBlock => Self::Dot,
            Self::Dot => Self::Braille,
        }
    }

    fn as_ratatui(self) -> Marker {
        match self {
            Self::Braille => Marker::Braille,
            Self::HalfBlock => Marker::HalfBlock,
            Self::Dot => Marker::Dot,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TraceState {
    pub(crate) x: f64,
    pub(crate) curve_index: usize,
}

pub(crate) struct GraphState {
    pub(crate) curves: Vec<PlotCurve>,
    pub(crate) x_bounds: [f64; 2],
    pub(crate) y_bounds: [f64; 2],
    default_x_bounds: [f64; 2],
    default_y_bounds: Option<[f64; 2]>,
    pub(crate) auto_y: bool,
    pub(crate) marker: PlotMarker,
    pub(crate) trace: Option<TraceState>,
}

impl GraphState {
    pub(crate) fn from_spec(spec: PlotSpec) -> Self {
        let x_bounds = spec.x_bounds.unwrap_or(DEFAULT_X_BOUNDS);
        let auto_y = spec.y_bounds.is_none();
        let y_bounds = spec.y_bounds.unwrap_or(DEFAULT_Y_BOUNDS);
        Self {
            curves: spec.curves,
            x_bounds,
            y_bounds,
            default_x_bounds: x_bounds,
            default_y_bounds: spec.y_bounds,
            auto_y,
            marker: PlotMarker::Braille,
            trace: None,
        }
    }

    pub(crate) fn pan_x(&mut self, fraction: f64) {
        let span = self.x_bounds[1] - self.x_bounds[0];
        let delta = span * fraction;
        let next = [self.x_bounds[0] + delta, self.x_bounds[1] + delta];
        if next[0].is_finite() && next[1].is_finite() && next[0] < next[1] {
            self.x_bounds = next;
        }
    }

    pub(crate) fn pan_y(&mut self, fraction: f64) {
        self.auto_y = false;
        let span = self.y_bounds[1] - self.y_bounds[0];
        let delta = span * fraction;
        let next = [self.y_bounds[0] + delta, self.y_bounds[1] + delta];
        if next[0].is_finite() && next[1].is_finite() && next[0] < next[1] {
            self.y_bounds = next;
        }
    }

    pub(crate) fn zoom(&mut self, factor: f64) {
        let x_center = self
            .trace
            .map(|t| t.x)
            .unwrap_or(0.5 * (self.x_bounds[0] + self.x_bounds[1]));
        if let Some(next_x) = scale_bounds(self.x_bounds, x_center, factor) {
            self.x_bounds = next_x;
        }
        if !self.auto_y {
            let y_center = 0.5 * (self.y_bounds[0] + self.y_bounds[1]);
            if let Some(next_y) = scale_bounds(self.y_bounds, y_center, factor) {
                self.y_bounds = next_y;
            }
        }
    }

    pub(crate) fn enable_auto_y(&mut self) {
        self.auto_y = true;
    }

    pub(crate) fn reset(&mut self) {
        self.x_bounds = self.default_x_bounds;
        self.auto_y = self.default_y_bounds.is_none();
        if let Some(y) = self.default_y_bounds {
            self.y_bounds = y;
        }
        if let Some(trace) = &mut self.trace {
            trace.x = 0.5 * (self.x_bounds[0] + self.x_bounds[1]);
        }
    }

    pub(crate) fn cycle_marker(&mut self) {
        self.marker = self.marker.next();
    }

    pub(crate) fn toggle_trace(&mut self) {
        if self.trace.is_some() {
            self.trace = None;
        } else {
            self.trace = Some(TraceState {
                x: 0.5 * (self.x_bounds[0] + self.x_bounds[1]),
                curve_index: 0,
            });
        }
    }

    pub(crate) fn step_trace(&mut self, direction: f64) {
        let Some(mut trace) = self.trace else {
            return;
        };
        let span = self.x_bounds[1] - self.x_bounds[0];
        let step = span * 0.025 * direction;
        let next_x = trace.x + step;
        if !next_x.is_finite() {
            return;
        }
        trace.x = next_x;
        if trace.x < self.x_bounds[0] {
            let shift = trace.x - self.x_bounds[0];
            self.x_bounds = [self.x_bounds[0] + shift, self.x_bounds[1] + shift];
        } else if trace.x > self.x_bounds[1] {
            let shift = trace.x - self.x_bounds[1];
            self.x_bounds = [self.x_bounds[0] + shift, self.x_bounds[1] + shift];
        }
        self.trace = Some(trace);
    }

    pub(crate) fn cycle_trace_curve(&mut self, delta: isize) {
        if let Some(trace) = &mut self.trace
            && !self.curves.is_empty()
        {
            let len = self.curves.len() as isize;
            trace.curve_index = (trace.curve_index as isize + delta).rem_euclid(len) as usize;
        }
    }

    pub(crate) fn draw(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        calculator: &Calculator,
        focused: bool,
    ) {
        let plot_cols = area.width.saturating_sub(2);
        let sample_count = (usize::from(plot_cols.max(20)) * 4).clamp(80, 1200);
        let [x_min, x_max] = self.x_bounds;
        let x_span = x_max - x_min;

        let mut sampled_curves: Vec<Vec<(f64, Option<f64>)>> =
            Vec::with_capacity(self.curves.len());
        let mut all_finite_y = Vec::new();
        for curve in &self.curves {
            let mut points = Vec::with_capacity(sample_count + 1);
            for i in 0..=sample_count {
                let x = x_min + x_span * (i as f64 / sample_count as f64);
                let y = calculator.eval_expr(&curve.expr, &[("x", x)]).ok();
                if let Some(val) = y {
                    all_finite_y.push(val);
                }
                points.push((x, y));
            }
            sampled_curves.push(points);
        }

        if self.auto_y {
            self.y_bounds = compute_auto_y(&all_finite_y);
        }
        let [y_min, y_max] = self.y_bounds;
        let y_span = y_max - y_min;

        // Build zero-axis reference lines first so curves render on top.
        let mut axis_segments: Vec<Vec<(f64, f64)>> = Vec::new();
        if x_min <= 0.0 && 0.0 <= x_max {
            axis_segments.push(vec![(0.0, y_min), (0.0, y_max)]);
        }
        if y_min <= 0.0 && 0.0 <= y_max {
            axis_segments.push(vec![(x_min, 0.0), (x_max, 0.0)]);
        }

        // Split each curve into contiguous finite segments without asymptote bars.
        let mut curve_segments: Vec<(Color, Vec<Vec<(f64, f64)>>)> =
            Vec::with_capacity(sampled_curves.len());
        for (idx, samples) in sampled_curves.iter().enumerate() {
            let color = CURVE_COLORS[idx % CURVE_COLORS.len()];
            let segments = split_segments(samples, self.y_bounds);
            curve_segments.push((color, segments));
        }

        // Evaluate trace point if active.
        let trace_point: Option<(f64, Option<f64>, Color)> = self.trace.and_then(|trace| {
            let curve = self.curves.get(trace.curve_index)?;
            let color = CURVE_COLORS[trace.curve_index % CURVE_COLORS.len()];
            let y = calculator.eval_expr(&curve.expr, &[("x", trace.x)]).ok();
            Some((trace.x, y, color))
        });
        let trace_data: Vec<(f64, f64)> = trace_point
            .and_then(|(x, y, _)| y.map(|y| vec![(x, y)]))
            .unwrap_or_default();

        let marker = self.marker.as_ratatui();
        let mut datasets: Vec<Dataset<'_>> = Vec::new();
        for seg in &axis_segments {
            datasets.push(
                Dataset::default()
                    .marker(marker)
                    .graph_type(GraphType::Line)
                    .style(Style::new().dark_gray())
                    .data(seg),
            );
        }
        for (color, segments) in &curve_segments {
            for seg in segments {
                let graph_type = if seg.len() == 1 {
                    GraphType::Scatter
                } else {
                    GraphType::Line
                };
                datasets.push(
                    Dataset::default()
                        .marker(marker)
                        .graph_type(graph_type)
                        .style(Style::new().fg(*color))
                        .data(seg),
                );
            }
        }
        if !trace_data.is_empty() {
            datasets.push(
                Dataset::default()
                    .marker(Marker::Dot)
                    .graph_type(GraphType::Scatter)
                    .style(Style::new().white().bold())
                    .data(&trace_data),
            );
        }

        let title = self.title_line(focused, trace_point);
        let border_style = if focused {
            Style::new().green().bold()
        } else {
            Style::new().dark_gray()
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(border_style)
            .title(title);

        let x_mid = 0.5 * (x_min + x_max);
        let y_mid = 0.5 * (y_min + y_max);
        let x_labels = vec![
            Span::raw(format_axis_label(x_min, x_span)).gray(),
            Span::raw(format_axis_label(x_mid, x_span)).gray(),
            Span::raw(format_axis_label(x_max, x_span)).gray(),
        ];
        let y_labels = vec![
            Span::raw(format_axis_label(y_min, y_span)).gray(),
            Span::raw(format_axis_label(y_mid, y_span)).gray(),
            Span::raw(format_axis_label(y_max, y_span)).gray(),
        ];

        let chart = Chart::new(datasets)
            .block(block)
            .legend_position(None)
            .x_axis(
                Axis::default()
                    .style(Style::new().dark_gray())
                    .bounds(self.x_bounds)
                    .labels(x_labels),
            )
            .y_axis(
                Axis::default()
                    .style(Style::new().dark_gray())
                    .bounds(self.y_bounds)
                    .labels(y_labels),
            );
        frame.render_widget(chart, area);
    }

    fn title_line(
        &self,
        focused: bool,
        trace_point: Option<(f64, Option<f64>, Color)>,
    ) -> Line<'static> {
        let base = if focused {
            Style::new().green().bold()
        } else {
            Style::new().gray()
        };
        let mut spans = vec![Span::styled(" Graph: ", base)];
        for (idx, curve) in self.curves.iter().enumerate() {
            if idx > 0 {
                spans.push(Span::styled("; ", base));
            }
            let color = CURVE_COLORS[idx % CURVE_COLORS.len()];
            let mut style = Style::new().fg(color);
            if self.trace.is_some_and(|t| t.curve_index == idx) {
                style = style.bold();
            }
            spans.push(Span::styled(curve.label.clone(), style));
        }
        if let Some((tx, ty, color)) = trace_point {
            let y_str = match ty {
                Some(v) => format_number(v),
                None => "undef".into(),
            };
            spans.push(Span::styled(
                format!("  (x = {}, y = {y_str})", format_number(tx)),
                Style::new().fg(color).bold(),
            ));
        }
        spans.push(Span::styled(" ", base));
        Line::from(spans)
    }
}

fn scale_bounds(bounds: [f64; 2], anchor: f64, factor: f64) -> Option<[f64; 2]> {
    let next = [
        anchor + (bounds[0] - anchor) * factor,
        anchor + (bounds[1] - anchor) * factor,
    ];
    let span = next[1] - next[0];
    if next[0].is_finite()
        && next[1].is_finite()
        && span.is_finite()
        && (MIN_SPAN..=MAX_SPAN).contains(&span)
    {
        Some(next)
    } else {
        None
    }
}

pub(crate) fn compute_auto_y(values: &[f64]) -> [f64; 2] {
    if values.is_empty() {
        return DEFAULT_Y_BOUNDS;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let min = sorted[0];
    let max = sorted[sorted.len() - 1];
    let span = max - min;
    if !span.is_finite() || span < 1e-12 {
        let pad = (min.abs() * 0.1).max(1.0);
        return [min - pad, max + pad];
    }

    let percentile = |p: f64| -> f64 {
        let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
        sorted[idx]
    };
    let p05 = percentile(0.05);
    let p95 = percentile(0.95);
    let q1 = percentile(0.25);
    let q3 = percentile(0.75);
    let central = (p95 - p05).max(q3 - q1);

    let (lo, hi) = if central > 1e-12 && span > 10.0 * central {
        (
            (p05 - 0.25 * central).max(min),
            (p95 + 0.25 * central).min(max),
        )
    } else {
        (min, max)
    };
    let pad = ((hi - lo) * 0.1).max(1e-6);
    [lo - pad, hi + pad]
}

pub(crate) fn split_segments(
    samples: &[(f64, Option<f64>)],
    y_bounds: [f64; 2],
) -> Vec<Vec<(f64, f64)>> {
    let [y_min, y_max] = y_bounds;
    let y_span = (y_max - y_min).max(1e-12);
    let soft_lo = y_min - 2.0 * y_span;
    let soft_hi = y_max + 2.0 * y_span;

    let mut segments: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut current: Vec<(f64, f64)> = Vec::new();
    let mut prev: Option<(f64, f64)> = None;

    for &(x, maybe_y) in samples {
        let Some(y) = maybe_y else {
            if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
            prev = None;
            continue;
        };

        let in_soft = (soft_lo..=soft_hi).contains(&y);
        if let Some((_, py)) = prev
            && (y - py).abs() > y_span
        {
            if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
            if in_soft {
                current.push((x, y));
            }
            prev = Some((x, y));
            continue;
        }

        if in_soft {
            if current.is_empty()
                && let Some((px, py)) = prev
                && !(soft_lo..=soft_hi).contains(&py)
            {
                let edge = if py > y_max { y_max } else { y_min };
                if let Some(ex) = interpolate_x(px, py, x, y, edge) {
                    current.push((ex, edge));
                }
            }
            current.push((x, y));
        } else if !current.is_empty() {
            if let Some((px, py)) = prev {
                let edge = if y > y_max { y_max } else { y_min };
                if let Some(ex) = interpolate_x(px, py, x, y, edge) {
                    current.push((ex, edge));
                }
            }
            segments.push(std::mem::take(&mut current));
        }

        prev = Some((x, y));
    }

    if !current.is_empty() {
        segments.push(current);
    }
    segments
}

fn interpolate_x(x0: f64, y0: f64, x1: f64, y1: f64, y_target: f64) -> Option<f64> {
    let dy = y1 - y0;
    if dy.abs() < f64::EPSILON {
        return None;
    }
    let t = ((y_target - y0) / dy).clamp(0.0, 1.0);
    let x = x0 + t * (x1 - x0);
    x.is_finite().then_some(x)
}

fn format_axis_label(value: f64, span: f64) -> String {
    if value.abs() <= span.abs() * 1e-9 {
        return "0".into();
    }
    let abs = value.abs();
    if !(1e-3..1e6).contains(&abs) {
        let raw = format!("{value:.2e}");
        if let Some((mantissa, exp)) = raw.split_once('e') {
            let trimmed = mantissa.trim_end_matches('0').trim_end_matches('.');
            return format!("{trimmed}e{exp}");
        }
        return raw;
    }
    let decimals = if abs >= 100.0 {
        0
    } else if abs >= 10.0 {
        1
    } else if abs >= 1.0 {
        2
    } else {
        3
    };
    let raw = format!("{value:.decimals$}");
    if raw.contains('.') {
        raw.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calculator::{Calculator, Outcome};

    #[test]
    fn auto_y_preserves_smooth_curves_and_clips_asymptote_spikes() {
        // Constant curve gets symmetric padding.
        let constant = compute_auto_y(&[5.0; 50]);
        assert_eq!(constant, [4.0, 6.0]);

        // Smooth parabola x^2 on [-10, 10] stays unclipped with ~10% padding.
        let parabola: Vec<f64> = (0..=200)
            .map(|i| {
                let x = -10.0 + 0.1 * i as f64;
                x * x
            })
            .collect();
        let [lo, hi] = compute_auto_y(&parabola);
        assert!(lo <= 0.0 && hi >= 100.0 && hi < 120.0, "[{lo}, {hi}]");

        // Asymptotic 1/x doesn't collapse visible region to a flat line.
        let reciprocal: Vec<f64> = (0..=200)
            .filter_map(|i| {
                let x = -10.0 + 0.1 * i as f64 + 0.0001;
                Some(1.0 / x)
            })
            .collect();
        let [lo, hi] = compute_auto_y(&reciprocal);
        assert!(lo > -50.0 && hi < 50.0, "[{lo}, {hi}]");
    }

    #[test]
    fn splits_domain_breaks_and_vertical_asymptotes() {
        let samples = vec![
            (-2.0, None),
            (-1.0, None),
            (0.0, Some(0.0)),
            (1.0, Some(1.0)),
            (2.0, Some(1.414)),
        ];
        let segs = split_segments(&samples, [-1.0, 3.0]);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].len(), 3);

        // Sign-flip jump across y_bounds breaks into two separate segments.
        let asymptote = vec![
            (-0.2, Some(-5.0)),
            (-0.05, Some(-20.0)),
            (0.05, Some(20.0)),
            (0.2, Some(5.0)),
        ];
        let segs = split_segments(&asymptote, [-10.0, 10.0]);
        assert_eq!(segs.len(), 2);
    }

    #[test]
    fn pan_zoom_trace_and_reset_update_viewport() {
        let mut calc = Calculator::default();
        let Outcome::Plot(spec) = calc.submit(":plot sin(x); cos(x) [-5..5]").unwrap() else {
            panic!("expected plot");
        };
        let mut graph = GraphState::from_spec(spec);
        assert_eq!(graph.x_bounds, [-5.0, 5.0]);
        assert!(graph.auto_y);

        graph.pan_x(0.1);
        assert!((graph.x_bounds[0] - -4.0).abs() < 1e-12);
        assert!((graph.x_bounds[1] - 6.0).abs() < 1e-12);

        graph.pan_y(0.1);
        assert!(!graph.auto_y);

        graph.zoom(0.5);
        assert!(((graph.x_bounds[1] - graph.x_bounds[0]) - 5.0).abs() < 1e-12);

        graph.toggle_trace();
        assert_eq!(graph.trace.unwrap().curve_index, 0);
        graph.cycle_trace_curve(1);
        assert_eq!(graph.trace.unwrap().curve_index, 1);
        let start_x = graph.trace.unwrap().x;
        graph.step_trace(1.0);
        assert!(graph.trace.unwrap().x > start_x);

        graph.reset();
        assert_eq!(graph.x_bounds, [-5.0, 5.0]);
        assert!(graph.auto_y);
    }
}
