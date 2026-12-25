//! Bounded, per-peer telemetry plots. Missing observations leave gaps.
use super::{tokens as t, Message};
use iced::{
    widget::canvas::{self, Frame, Path, Stroke},
    Color, Point, Rectangle,
};
use racc_core::DeviceId;
use racc_telemetry::{ConnectionState, TelemetrySnapshot};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub(super) enum Tab {
    #[default]
    Stream,
    Network,
    Host,
    Events,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Metric {
    Latency,
    Jitter,
    Receive,
    Send,
    Frames,
    Packets,
    FrameLoss,
    Cpu,
    Process,
    Smoothed,
}
impl Metric {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Latency => "Round trip",
            Self::Jitter => "Jitter",
            Self::Receive => "Receive",
            Self::Send => "Host upload",
            Self::Frames => "Frame rate",
            Self::Packets => "Packet loss",
            Self::FrameLoss => "Frame loss",
            Self::Cpu => "Host CPU",
            Self::Process => "App CPU",
            Self::Smoothed => "Smoothed RTT",
        }
    }
    pub(super) fn color(self) -> Color {
        match self {
            Self::Latency | Self::Cpu => t::ACCENT,
            Self::Receive | Self::Jitter | Self::Process => t::CYAN,
            Self::Packets | Self::FrameLoss => t::AMBER,
            _ => t::ONLINE,
        }
    }
    fn value(self, data: &TelemetrySnapshot) -> Option<f32> {
        let s = data.session;
        let h = data.host;
        let reported = h.width > 0 && h.height > 0;
        let v = match self {
            Self::Latency => s.last_rtt_us? as f32 / 1000.,
            Self::Smoothed => s.srtt_us? as f32 / 1000.,
            Self::Jitter => s.jitter_us? as f32 / 1000.,
            Self::Receive => s.bitrate_bps as f32 / 1_000_000.,
            Self::Send => reported.then_some(h.actual_bitrate_kbps as f32 / 1000.)?,
            Self::Frames => s.fps as f32,
            Self::Packets => s.loss_fraction as f32 * 100.,
            Self::FrameLoss => s.frame_loss_fraction as f32 * 100.,
            Self::Cpu => reported.then_some(h.cpu_pct_x10 as f32 / 10.)?,
            Self::Process => h.process_cpu_pct_x10? as f32 / 10.,
        };
        (v.is_finite() && v >= 0.).then_some(v)
    }
    fn format(self, v: f32) -> String {
        match self {
            Self::Latency | Self::Smoothed => format!("{v:.1} ms"),
            Self::Jitter => format!("{v:.2} ms"),
            Self::Receive | Self::Send => format!("{v:.2} Mbps"),
            Self::Frames => format!("{v:.1} fps"),
            Self::Packets | Self::FrameLoss => format!("{v:.2}%"),
            _ => format!("{v:.1}%"),
        }
    }
}
const METRICS: [Metric; 10] = [
    Metric::Latency,
    Metric::Jitter,
    Metric::Receive,
    Metric::Send,
    Metric::Frames,
    Metric::Packets,
    Metric::FrameLoss,
    Metric::Cpu,
    Metric::Process,
    Metric::Smoothed,
];
// Keep both endpoints of a full minute at the native telemetry cadence.
const LIMIT: usize = 241;
const MAX_STEP: f32 = 0.5;
type Sample = (f32, f32);
#[derive(Default)]
pub(super) struct History {
    peer: Option<DeviceId>,
    samples: VecDeque<(Instant, [Option<f32>; 10])>,
    pub(super) revision: u64,
}
impl History {
    pub(super) fn record(
        &mut self,
        peer: Option<&DeviceId>,
        data: &TelemetrySnapshot,
        now: Instant,
    ) {
        let connected =
            data.session.connection_state == ConnectionState::Connected && peer.is_some();
        if !connected || self.peer.as_ref() != peer {
            self.samples.clear();
            self.peer = peer.cloned();
        }
        self.revision = self.revision.wrapping_add(1);
        if !connected {
            return;
        }
        while self.samples.len() >= LIMIT
            || self
                .samples
                .front()
                .is_some_and(|(at, _)| now.saturating_duration_since(*at) > Duration::from_secs(60))
        {
            self.samples.pop_front();
        }
        self.samples
            .push_back((now, METRICS.map(|m| m.value(data))));
    }
    pub(super) fn plot(&self, metric: Metric, seconds: u8) -> Plot {
        let mut points = Vec::with_capacity(self.samples.len());
        let mut starts = Vec::new();
        let mut previous: Option<f32> = None;
        let seconds = f32::from(seconds.clamp(1, 60));
        let mut current = None;
        if let Some((now, last)) = self.samples.back() {
            current = last[metric as usize];
            for (at, row) in &self.samples {
                let age = now.saturating_duration_since(*at).as_secs_f32();
                if age > seconds {
                    continue;
                }
                if let Some(value) = row[metric as usize] {
                    // A missing sample always splits the path, even on a short poll.
                    if previous.is_none_or(|last| last - age > MAX_STEP) {
                        starts.push(points.len());
                    }
                    points.push((age, value));
                    previous = Some(age);
                } else {
                    previous = None;
                }
            }
        }
        Plot {
            cache: canvas::Cache::new(),
            metric,
            seconds,
            points,
            current,
            starts,
        }
    }
}
pub(super) struct Plot {
    cache: canvas::Cache,
    metric: Metric,
    seconds: f32,
    points: Vec<Sample>,
    current: Option<f32>,
    starts: Vec<usize>,
}
impl Plot {
    pub(super) fn color(&self) -> Color {
        if matches!(self.metric, Metric::Packets | Metric::FrameLoss)
            && self
                .current
                .is_some_and(|v| v > t::LOSS_WARNING_FRACTION as f32 * 100.)
        {
            t::OFFLINE
        } else {
            self.metric.color()
        }
    }
    pub(super) fn value(&self) -> String {
        self.current
            .map_or_else(|| "—".into(), |v| self.metric.format(v))
    }
    pub(super) fn summary(&self) -> String {
        if self.points.is_empty() {
            return "Waiting for samples".into();
        }
        let (sum, max) = self
            .points
            .iter()
            .fold((0., 0_f32), |(sum, max), (_, v)| (sum + v, max.max(*v)));
        format!(
            "Avg {}     Peak {}",
            self.metric.format(sum / self.points.len() as f32),
            self.metric.format(max)
        )
    }
}
impl Plot {
    // Round the scale outwards. A narrow band for a nearly constant bitrate
    // retains detail while fixed percentage and FPS scales avoid visual drift.
    fn scale(&self) -> (f32, f32) {
        let (min, max) = self
            .points
            .iter()
            .fold((f32::MAX, 0_f32), |(a, b), (_, v)| (a.min(*v), b.max(*v)));
        match self.metric {
            Metric::Frames => (0., max.ceil().max(30.)),
            Metric::Cpu | Metric::Process => (0., max.ceil().max(100.)),
            _ if self.points.is_empty() => (0., 1.),
            _ => {
                let span = (max - min).max(max * 0.05).max(0.04);
                let magnitude = 10_f32.powf((span / 4.).log10().floor());
                let step = (span / 4. / magnitude).ceil() * magnitude;
                let lo = ((min - step * 0.5) / step).floor().max(0.) * step;
                let hi = ((max + step * 0.5) / step).ceil() * step;
                (lo, hi.max(lo + step))
            }
        }
    }

    fn nearest(&self, age: f32) -> Option<Sample> {
        let i = self.points.partition_point(|p| p.0 > age);
        let left = i.checked_sub(1).and_then(|n| self.points.get(n));
        left.into_iter()
            .chain(self.points.get(i))
            .copied()
            .min_by(|a, b| (a.0 - age).abs().total_cmp(&(b.0 - age).abs()))
            .filter(|point| (point.0 - age).abs() <= MAX_STEP / 2.)
    }
}

fn axis_value(value: f32) -> String {
    if value >= 1000. {
        return format!("{:.1}k", value / 1000.);
    }
    format!("{value:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

impl canvas::Program<Message> for Plot {
    type State = bool;
    fn draw(
        &self,
        _: &bool,
        renderer: &iced::Renderer,
        _: &iced::Theme,
        bounds: Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        use iced::alignment::{Horizontal, Vertical};

        let w = bounds.width;
        let h = bounds.height;
        let left = t::DEVICE_TILE_SIZE;
        let right = w - t::SPACE_1;
        let top = t::SPACE_2;
        let base = h - t::TITLE_SIZE;
        if right <= left || base <= top {
            return vec![];
        }
        // Each immutable plot lives for one telemetry tick. Reuse the
        // tessellated area between video frames, except during inspection.
        let render = |f: &mut Frame| {
            let c = self.color();
            let line = |color, width| Stroke::default().with_color(color).with_width(width);
            let caption = |content: String, x, y, align: Horizontal| canvas::Text {
                position: Point::new(x, y),
                content,
                size: t::META_SIZE.into(),
                color: t::MUTED,
                align_x: align.into(),
                align_y: Vertical::Center,
                ..Default::default()
            };
            let (lo, hi) = self.scale();
            let xy = |(age, v): Sample| {
                Point::new(
                    left + (right - left) * (1. - age / self.seconds),
                    base - (base - top) * (v - lo) / (hi - lo),
                )
            };
            for y in [top, (base + top) * 0.5, base] {
                f.stroke(
                    &Path::line(Point::new(left, y), Point::new(right, y)),
                    line(t::BORDER, t::BORDER_WIDTH),
                );
            }
            if !self.points.is_empty() {
                for (v, y) in [(hi, top), (lo, base)] {
                    f.fill_text(caption(
                        axis_value(v),
                        left - t::SPACE_1,
                        y,
                        Horizontal::Right,
                    ));
                }
            }
            for (i, &start) in self.starts.iter().enumerate() {
                let end = self.starts.get(i + 1).copied().unwrap_or(self.points.len());
                let segment = &self.points[start..end];
                let first = xy(segment[0]);
                let last = xy(segment[segment.len() - 1]);
                if segment.len() > 1 {
                    let trace = |p: &mut canvas::path::Builder| {
                        p.move_to(first);
                        for sample in segment.iter().skip(1) {
                            p.line_to(xy(*sample));
                        }
                    };
                    f.fill(
                        &Path::new(|p| {
                            trace(p);
                            p.line_to(Point::new(last.x, base));
                            p.line_to(Point::new(first.x, base));
                            p.close();
                        }),
                        Color { a: 0.12, ..c },
                    );
                    f.stroke(
                        &Path::new(trace),
                        line(c, t::FOCUS_RING_WIDTH).with_line_join(canvas::LineJoin::Round),
                    );
                }
                if segment.len() == 1 || end == self.points.len() {
                    f.fill(&Path::circle(last, t::RAIL_INDICATOR_WIDTH), c);
                }
            }

            let hover = cursor
                .position_in(bounds)
                .filter(|p| p.x >= left && p.y <= base)
                .and_then(|p| self.nearest(self.seconds * (right - p.x) / (right - left)));
            let axis_y = h - t::SPACE_2;
            if let Some(sample) = hover {
                let pt = xy(sample);
                f.stroke(
                    &Path::line(Point::new(pt.x, top), Point::new(pt.x, base)),
                    line(t::TEXT, t::BORDER_WIDTH),
                );
                f.fill(&Path::circle(pt, t::SPACE_1), t::TEXT);
                // Reserve the axis strip for the readout to avoid covering data.
                let width = t::PLOT_TOOLTIP_WIDTH.min(w);
                let x = (w - width) * 0.5;
                f.fill_rectangle(
                    Point::new(x, base + t::SPACE_1),
                    iced::Size::new(width, h - base - t::SPACE_1),
                    t::RAIL,
                );
                f.fill_text(canvas::Text {
                    color: t::TEXT,
                    ..caption(
                        format!("{:.2}s ago    {}", sample.0, self.metric.format(sample.1)),
                        w / 2.,
                        axis_y,
                        Horizontal::Center,
                    )
                });
            } else {
                f.fill_text(caption(
                    format!("−{}s", self.seconds),
                    left,
                    axis_y,
                    Horizontal::Left,
                ));
                f.fill_text(caption(
                    format!("−{}s", self.seconds / 2.),
                    (right + left) / 2.,
                    axis_y,
                    Horizontal::Center,
                ));
                f.fill_text(caption("Now".into(), right, axis_y, Horizontal::Right));
            }
        };
        if cursor.is_over(bounds) {
            let mut frame = Frame::new(renderer, bounds.size());
            render(&mut frame);
            vec![frame.into_geometry()]
        } else {
            vec![self.cache.draw(renderer, bounds.size(), render)]
        }
    }
    fn update(
        &self,
        over: &mut bool,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if !matches!(
            event,
            iced::Event::Mouse(
                iced::mouse::Event::CursorMoved { .. } | iced::mouse::Event::CursorLeft
            )
        ) {
            return None;
        }
        let was_over = *over;
        *over = cursor.is_over(bounds);
        (*over || was_over).then(canvas::Action::request_redraw)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn samples_are_bounded_scoped_and_missing_is_not_zero() {
        let mut h = History::default();
        let mut data = racc_telemetry::TelemetryHub::new().snapshot(0);
        data.session.connection_state = ConnectionState::Connected;
        let peer = DeviceId::new("one").expect("fixture");
        let start = Instant::now();
        for i in 0..300 {
            h.record(Some(&peer), &data, start + Duration::from_millis(i * 250));
        }
        assert_eq!(h.samples.len(), LIMIT);
        assert_eq!(h.plot(Metric::Frames, 15).points.len(), 61);
        assert_eq!(h.plot(Metric::Latency, 15).value(), "—");
        let other = DeviceId::new("two").expect("fixture");
        h.record(Some(&other), &data, start + Duration::from_secs(76));
        assert_eq!(h.samples.len(), 1);
        data.session.connection_state = ConnectionState::Disconnected;
        h.record(Some(&other), &data, start + Duration::from_secs(77));
        assert!(h.samples.is_empty());
    }

    #[test]
    fn absent_samples_and_slow_ticks_leave_real_gaps() {
        let mut h = History::default();
        let mut data = racc_telemetry::TelemetryHub::new().snapshot(0);
        data.session.connection_state = ConnectionState::Connected;
        let peer = DeviceId::new("desktop").expect("fixture");
        let start = Instant::now();
        for (at, rtt) in [
            (0, Some(6000)),
            (250, None),
            (500, Some(7000)),
            (750, Some(8000)),
            (3000, Some(9000)),
        ] {
            data.session.last_rtt_us = rtt;
            h.record(Some(&peer), &data, start + Duration::from_millis(at));
        }
        let plot = h.plot(Metric::Latency, 15);
        assert_eq!(plot.starts, [0, 1, 3]);
        assert_eq!(plot.nearest(2.28), Some((2.25, 8.)));
        assert_eq!(plot.nearest(1.), None);
        assert_eq!(plot.nearest(10.), None);
        assert_eq!(plot.value(), "9.0 ms");
        assert_eq!(plot.summary(), "Avg 7.5 ms     Peak 9.0 ms");
    }

    #[test]
    fn axes_contain_flat_and_varying_data_without_zero_span() {
        let mut plot = History::default().plot(Metric::Receive, 60);
        for sample in [0., 0.005, 0.03, 3.45, 100., 4000.] {
            plot.points.push((0., sample));
            let (lo, hi) = plot.scale();
            assert!(lo >= 0. && hi > lo && hi >= sample && hi.is_finite());
        }
        assert_eq!(axis_value(0.), "0");
        assert_eq!(axis_value(100.), "100");
        assert_eq!(axis_value(3.40), "3.4");
        plot.points = vec![(0., 30.)];
        plot.metric = Metric::Frames;
        assert_eq!(plot.scale(), (0., 30.));
        plot.metric = Metric::Cpu;
        assert_eq!(plot.scale(), (0., 100.));
    }
}
