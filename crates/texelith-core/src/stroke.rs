//! Portable vector brush data and a bounded, arc-length sampler (revision 2).
//!
//! Commands quantize UV and pressure to a 2^-48 grid (nearest, ties up), merge
//! forward collinear events with linear pressure, then sample at radius/8.
//! Arc lengths use integer square roots in 2^-63 UV units; spacing is rounded
//! to that same grid. Turns, reversals and pressure breakpoints remain intact.

use crate::{CoreError, MaskMode};
use serde::{Deserialize, Serialize};

pub const MAX_PAINT_LAYER_POINTS: usize = 1_000_000;
pub const MAX_BRUSH_POINTS: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrokeId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brush {
    /// Radius in normalized source UV units, in (0, 1].
    pub radius: f32,
    pub hardness: f32,
    pub opacity: f32,
    pub mode: MaskMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrushSample {
    pub uv: [f32; 2],
    pub pressure: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrushStroke {
    pub id: StrokeId,
    pub brush: Brush,
    /// Replay in this order; no raster data is retained by core or history.
    pub points: Vec<BrushSample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projected: Option<Box<ProjectedStroke>>,
}

/// Camera used by the model preview. Matrix rows transform object positions to
/// WebGPU clip space, with top-left screen coordinates and depth in [0, 1].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionCamera {
    pub clip_rows: [[f32; 4]; 4],
    pub eye: [f32; 3],
    pub viewport: crate::Extent,
}

/// Brush depth is rerendered from the referenced mesh and stored camera.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectedStroke {
    pub mesh_hash: [u8; 32],
    pub footprint: ProjectedFootprint,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ProjectedFootprint {
    Stamps {
        camera: ProjectionCamera,
        /// Samples use normalized viewport coordinates. Brush radius is in
        /// units of the longest viewport dimension.
        stamps: Vec<BrushSample>,
        facing: bool,
    },
    /// Lowest triangle index in the UV island, plus one. Zero is background.
    Fill { island: u32 },
}

impl ProjectedStroke {
    fn point_count(&self) -> usize {
        match &self.footprint {
            ProjectedFootprint::Stamps { stamps, .. } => stamps.len(),
            ProjectedFootprint::Fill { .. } => 1,
        }
    }

    fn validate(&self) -> Result<(), CoreError> {
        match &self.footprint {
            ProjectedFootprint::Stamps { camera, stamps, .. } => {
                camera.viewport.validate()?;
                if !camera
                    .clip_rows
                    .iter()
                    .flatten()
                    .chain(&camera.eye)
                    .all(|v| v.is_finite())
                {
                    return Err(invalid("projection camera must be finite"));
                }
                for stamp in stamps {
                    stamp.validate()?;
                }
            }
            ProjectedFootprint::Fill { island: 0 } => return Err(invalid("invalid UV island ID")),
            ProjectedFootprint::Fill { .. } => {}
        }
        Ok(())
    }

    fn hash(&self, hash: &mut blake3::Hasher) {
        hash.update(&self.mesh_hash);
        match &self.footprint {
            ProjectedFootprint::Stamps {
                camera,
                stamps,
                facing,
            } => {
                hash.update(&[0, u8::from(*facing)]);
                hash.update(&camera.viewport.width.to_le_bytes());
                hash.update(&camera.viewport.height.to_le_bytes());
                hash_floats(
                    hash,
                    camera
                        .clip_rows
                        .iter()
                        .flatten()
                        .chain(&camera.eye)
                        .copied(),
                );
                hash_samples(hash, stamps);
            }
            ProjectedFootprint::Fill { island } => {
                hash.update(&[1]);
                hash.update(&island.to_le_bytes());
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaintValues {
    pub color: Option<[f32; 3]>,
    pub roughness: Option<f32>,
    pub metallic: Option<f32>,
    pub height: Option<f32>,
}

impl PaintValues {
    pub(crate) fn channel(&self, port: crate::OutputPort) -> Option<&[f32]> {
        use crate::OutputPort::*;
        match port {
            Albedo => self.color.as_ref().map(|rgb| rgb.as_slice()),
            Height => self.height.as_ref().map(std::slice::from_ref),
            Roughness => self.roughness.as_ref().map(std::slice::from_ref),
            Metallic => self.metallic.as_ref().map(std::slice::from_ref),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        if *self == Self::default() {
            return Err(invalid("paint requires at least one channel"));
        }
        for port in crate::layers::CHANNELS {
            if self
                .channel(port)
                .is_some_and(|v| !v.iter().copied().all(unit))
            {
                return Err(invalid("paint values must be finite and in [0, 1]"));
            }
        }
        Ok(())
    }

    pub(crate) fn validate_for_stroke(
        &self,
        erase: bool,
        source: Option<CloneSource>,
    ) -> Result<(), CoreError> {
        if let Some(source) = source {
            if erase || *self != Self::default() {
                return Err(invalid(
                    "clone strokes cannot erase or contain paint values",
                ));
            }
            if !source.offset.iter().all(|v| v.abs() < 1.0) {
                return Err(invalid("clone UV offset must be finite and within (-1, 1)"));
            }
            return Ok(());
        }
        if !erase {
            return self.validate();
        }
        if *self != Self::default() {
            return Err(invalid("erase strokes cannot contain paint values"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloneMode {
    Clone,
    Heal,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloneSource {
    /// Source minus destination in repeat-wrapped UV space.
    pub offset: [f32; 2],
    pub mode: CloneMode,
}

impl CloneSource {
    pub(crate) fn hash(self, hash: &mut blake3::Hasher) {
        for value in self.offset {
            hash.update(&zero(value).to_bits().to_le_bytes());
        }
        hash.update(&[match self.mode {
            CloneMode::Clone => 0,
            CloneMode::Heal => 1,
        }]);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaintStroke {
    pub stroke: BrushStroke,
    pub paint: PaintValues,
    #[serde(default, skip_serializing_if = "is_false")]
    pub erase: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone: Option<CloneSource>,
}

impl PaintStroke {
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.clone.is_some() && self.stroke.projected.is_some() {
            return Err(invalid("clone strokes require UV coordinates"));
        }
        self.paint.validate_for_stroke(self.erase, self.clone)?;
        self.stroke.validate_with_limit(MAX_PAINT_LAYER_POINTS)
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

fn invalid(message: &'static str) -> CoreError {
    CoreError::InvalidMaterial(message)
}

fn unit(value: f32) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

fn zero(value: f32) -> f32 {
    if value == 0.0 { 0.0 } else { value }
}

impl Brush {
    pub fn validate(&self) -> Result<(), CoreError> {
        if !unit(self.radius) || self.radius == 0.0 {
            return Err(invalid("brush radius must be in (0, 1] UV units"));
        }
        if !unit(self.hardness) || !unit(self.opacity) {
            return Err(invalid("brush hardness and opacity must be in [0, 1]"));
        }
        Ok(())
    }

    fn canonical(self) -> Self {
        Self {
            hardness: zero(self.hardness),
            opacity: zero(self.opacity),
            ..self
        }
    }
}

impl BrushSample {
    pub fn validate(&self) -> Result<(), CoreError> {
        if !self.uv.into_iter().all(unit) || !unit(self.pressure) {
            return Err(invalid(
                "brush UV and pressure must be finite and in [0, 1]",
            ));
        }
        Ok(())
    }
}

impl BrushStroke {
    pub fn point_count(&self) -> usize {
        self.projected
            .as_ref()
            .map_or(self.points.len(), |s| s.point_count())
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.point_count() * size_of::<BrushSample>()
            + self
                .projected
                .as_ref()
                .map_or(0, |_| size_of::<ProjectedStroke>())
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        self.validate_with_limit(MAX_BRUSH_POINTS)
    }

    fn validate_with_limit(&self, limit: usize) -> Result<(), CoreError> {
        self.brush.validate()?;
        if self.point_count() == 0 || self.point_count() > limit {
            return Err(invalid(
                "stroke point count outside permitted range; finish and restart",
            ));
        }
        if let Some(projected) = &self.projected {
            if !self.points.is_empty() {
                return Err(invalid("projected stroke cannot contain UV points"));
            }
            return projected.validate();
        }
        for point in &self.points {
            point.validate()?;
        }
        for pair in self.points.windows(2) {
            if distance(pair[0], pair[1]) > f64::from(self.brush.radius) / 4.0 {
                return Err(invalid("stroke spacing exceeds radius/4"));
            }
        }
        Ok(())
    }
}

/// Versioned BLAKE3 identity of ordered strokes. IDs identify edits, not pixels.
/// Empty data retains the original zero digest; scalar bits normalize signed zero.
pub fn stroke_digest(strokes: &[BrushStroke]) -> Result<[u8; 32], CoreError> {
    if strokes.is_empty() {
        return Ok([0; 32]);
    }
    let mut hash = blake3::Hasher::new();
    hash.update(b"texelith.brush-strokes\0");
    hash.update(&2u32.to_le_bytes());
    hash.update(&(strokes.len() as u64).to_le_bytes());
    let mut total = 0usize;
    for stroke in strokes {
        stroke.validate()?;
        total = total
            .checked_add(stroke.point_count())
            .ok_or_else(|| invalid("brush point limit exceeded"))?;
        if total > MAX_BRUSH_POINTS {
            return Err(invalid("brush point limit exceeded; finish and restart"));
        }
        hash_geometry(&mut hash, stroke);
    }
    Ok(*hash.finalize().as_bytes())
}

pub(crate) fn hash_geometry(hash: &mut blake3::Hasher, stroke: &BrushStroke) {
    for value in [
        stroke.brush.radius,
        stroke.brush.hardness,
        stroke.brush.opacity,
    ] {
        hash.update(&zero(value).to_bits().to_le_bytes());
    }
    hash.update(&[match stroke.brush.mode {
        MaskMode::Replace => 0,
        MaskMode::Add => 1,
        MaskMode::Subtract => 2,
    }]);
    hash_samples(hash, &stroke.points);
    // A zero-point geometry is reserved for projection. Legacy UV digests
    // retain their byte layout.
    if let Some(projected) = &stroke.projected {
        projected.hash(hash);
    }
}

fn hash_floats(hash: &mut blake3::Hasher, values: impl Iterator<Item = f32>) {
    for value in values {
        hash.update(&zero(value).to_bits().to_le_bytes());
    }
}

fn hash_samples(hash: &mut blake3::Hasher, points: &[BrushSample]) {
    hash.update(&(points.len() as u64).to_le_bytes());
    for point in points {
        hash_floats(hash, [point.uv[0], point.uv[1], point.pressure].into_iter());
    }
}

pub fn paint_stroke_digest(strokes: &[PaintStroke]) -> Result<[u8; 32], CoreError> {
    if strokes.is_empty() {
        return Ok([0; 32]);
    }
    let mut hash = blake3::Hasher::new();
    hash.update(b"texelith.paint-strokes\0");
    hash.update(&1u32.to_le_bytes());
    hash.update(&(strokes.len() as u64).to_le_bytes());
    let mut remaining = MAX_PAINT_LAYER_POINTS;
    for stroke in strokes {
        remaining = remaining
            .checked_sub(stroke.stroke.point_count())
            .ok_or_else(|| invalid("paint layer point limit exceeded"))?;
        stroke.validate()?;
        hash_geometry(&mut hash, &stroke.stroke);
        if let Some(source) = stroke.clone {
            hash.update(&[3]);
            source.hash(&mut hash);
            continue;
        }
        if stroke.erase {
            // Paint starts with a channel presence byte (0 or 1).
            hash.update(&[2]);
            continue;
        }
        for port in crate::layers::CHANNELS {
            let channel = stroke.paint.channel(port);
            hash.update(&[u8::from(channel.is_some())]);
            for value in channel.unwrap_or_default() {
                hash.update(&zero(*value).to_bits().to_le_bytes());
            }
        }
    }
    Ok(*hash.finalize().as_bytes())
}

fn distance(a: BrushSample, b: BrushSample) -> f64 {
    let dx = f64::from(b.uv[0]) - f64::from(a.uv[0]);
    let dy = f64::from(b.uv[1]) - f64::from(a.uv[1]);
    (dx * dx + dy * dy).sqrt()
}

#[derive(Clone, Debug)]
pub(crate) struct StrokeBuilder {
    pub(crate) stroke: BrushStroke,
    start: FixedSample,
    last: FixedSample,
    /// Finalized arc length before the current collinear run, in 2^-63 units.
    distance: u128,
    /// Replay prefix before this run; extending it must replace provisional samples.
    prefix_points: usize,
    input_count: usize,
    point_limit: usize,
}

const SAMPLE_SCALE: u64 = 1 << 48;
const SPACING_SCALE: u64 = 1 << 60; // radius/8 in 2^-63 arc-length units

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FixedSample([u64; 3]);

impl FixedSample {
    fn new(sample: BrushSample) -> Self {
        Self(
            [sample.uv[0], sample.uv[1], sample.pressure]
                .map(|value| (f64::from(value) * SAMPLE_SCALE as f64).round() as u64),
        )
    }

    fn replay(self) -> BrushSample {
        let [u, v, pressure] = self
            .0
            .map(|value| (value as f64 / SAMPLE_SCALE as f64) as f32);
        BrushSample {
            uv: [u, v],
            pressure,
        }
    }

    fn delta(self, end: Self) -> [i128; 3] {
        std::array::from_fn(|i| i128::from(end.0[i]) - i128::from(self.0[i]))
    }

    fn length(self, end: Self) -> u128 {
        let [dx, dy, _] = self.delta(end);
        // Coordinates have 48 fractional bits. The extra 30 squared bits give
        // lengths 63 fractional bits. The radicand is at most 2^127.
        (((dx * dx + dy * dy) as u128) << 30).isqrt()
    }

    fn extends(self, middle: Self, end: Self) -> bool {
        let a = self.delta(middle);
        let b = middle.delta(end);
        // Positive UV dot product preserves reversals and stationary pressure
        // changes. Cross products also require pressure to stay linear in UV.
        a[0] * b[0] + a[1] * b[1] > 0
            && a[0] * b[1] == a[1] * b[0]
            && a[0] * b[2] == a[2] * b[0]
            && a[1] * b[2] == a[2] * b[1]
    }

    fn interpolate(self, end: Self, offset: u128, length: u128) -> BrushSample {
        // Weighted nonnegative integers avoid cancellation and direction-specific
        // tie rounding. Products fit in 113 bits even across the full UV diagonal.
        Self(std::array::from_fn(|i| {
            ((u128::from(self.0[i]) * (length - offset)
                + u128::from(end.0[i]) * offset
                + length / 2)
                / length) as u64
        }))
        .replay()
    }
}

impl StrokeBuilder {
    pub(crate) fn projected(
        id: StrokeId,
        brush: Brush,
        projected: ProjectedStroke,
        point_limit: usize,
    ) -> Result<Self, CoreError> {
        let mut builder = Self::new(
            id,
            brush,
            BrushSample {
                uv: [0.; 2],
                pressure: 0.,
            },
            point_limit,
        )?;
        builder.stroke.points.clear();
        builder.stroke.projected = Some(Box::new(projected));
        builder.stroke.validate_with_limit(point_limit)?;
        Ok(builder)
    }

    pub(crate) fn new(
        id: StrokeId,
        brush: Brush,
        sample: BrushSample,
        point_limit: usize,
    ) -> Result<Self, CoreError> {
        brush.validate()?;
        sample.validate()?;
        let sample = FixedSample::new(sample);
        Ok(Self {
            stroke: BrushStroke {
                id,
                brush: brush.canonical(),
                points: vec![sample.replay()],
                projected: None,
            },
            start: sample,
            last: sample,
            distance: 0,
            prefix_points: 1,
            input_count: 1,
            point_limit,
        })
    }

    pub(crate) fn append(&mut self, samples: &[BrushSample]) -> Result<(), CoreError> {
        if let Some(projected) = &mut self.stroke.projected {
            let ProjectedFootprint::Stamps { stamps, .. } = &mut projected.footprint else {
                return Err(invalid("fill cannot be extended"));
            };
            if samples.len() > self.point_limit - stamps.len() {
                return Err(invalid("stroke input limit exceeded; finish and restart"));
            }
            for sample in samples {
                sample.validate()?;
                if stamps.last() != Some(sample) {
                    stamps.push(*sample);
                }
            }
            return Ok(());
        }
        if samples.len() > self.point_limit - self.input_count {
            return Err(invalid("stroke input limit exceeded; finish and restart"));
        }
        for sample in samples {
            sample.validate()?;
        }
        // Half the maximum spacing leaves room for f32 replay rounding. Only
        // conversion at the input/output boundary uses floats, never arc phase.
        let spacing = (f64::from(self.stroke.brush.radius) * SPACING_SCALE as f64).round() as u128;
        let mut pending = false;
        for sample in samples {
            let sample = FixedSample::new(*sample);
            if sample == self.last {
                continue;
            }
            if !self.start.extends(self.last, sample) {
                if pending {
                    self.sample_run(spacing)?;
                }
                self.distance += self.start.length(self.last);
                self.prefix_points = self.stroke.points.len();
                self.start = self.last;
            }
            self.last = sample;
            pending = true;
        }
        if pending {
            self.sample_run(spacing)?;
        }
        self.input_count += samples.len();
        Ok(())
    }

    fn sample_run(&mut self, spacing: u128) -> Result<(), CoreError> {
        // Recompute only the open run from its canonical endpoints, once per
        // run/batch, not per subdivision. Replace provisional samples from prior
        // append requests so their temporary endpoints cannot affect replay.
        self.stroke.points.truncate(self.prefix_points);
        let length = self.start.length(self.last);
        let end = self.distance + length;
        if length > 0 {
            if spacing == 0 || end / spacing >= self.point_limit as u128 {
                return Err(invalid(
                    "resampled stroke limit exceeded; finish and restart",
                ));
            }
            while self.stroke.points.len() as u128 * spacing <= end {
                let offset = self.stroke.points.len() as u128 * spacing - self.distance;
                self.stroke
                    .points
                    .push(self.start.interpolate(self.last, offset, length));
            }
        }
        Ok(())
    }

    pub(crate) fn preview(&self) -> Result<BrushStroke, CoreError> {
        let mut stroke = self.stroke.clone();
        if stroke.projected.is_none() {
            let last = self.last.replay();
            if stroke.points.last() != Some(&last) {
                stroke.points.push(last);
            }
        }
        stroke.validate_with_limit(self.point_limit)?;
        Ok(stroke)
    }

    pub(crate) fn byte_count(&self) -> usize {
        size_of::<Self>() + self.stroke.owned_bytes()
    }
}
