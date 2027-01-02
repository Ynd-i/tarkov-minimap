use super::*;
use crate::layout::{squircle, Stroke};

impl Device {
    unsafe fn stroke(&mut self, line: Stroke) -> Result<Option<ID2D1StrokeStyle>> {
        self.brush.SetColor(&color(line.color));
        let Some(pattern) = line.dash else {
            return Ok(None);
        };
        let lengths = pattern.map(|v| (v / line.width.max(0.01)) as f32);
        let id = lengths.map(f32::to_bits);
        if let std::collections::hash_map::Entry::Vacant(slot) = self.dashes.entry(id) {
            let style = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.,
                dashStyle: D2D1_DASH_STYLE_CUSTOM,
                dashOffset: 0.,
            };
            slot.insert(self.factory.CreateStrokeStyle(&style, Some(&lengths))?);
        }
        Ok(Some(self.dashes[&id].clone()))
    }

    /// Cache paths in local coordinates so identical glyphs can move without
    /// retessellating. Long polylines like trails are not retained.
    pub(super) unsafe fn path(
        &mut self,
        points: &[Point],
        closed: bool,
        filled: bool,
    ) -> Result<ID2D1PathGeometry> {
        let at = points[0];
        let relative = points
            .iter()
            .map(|p| point(p.offset(-at.x, -at.y)))
            .collect::<Vec<_>>();
        let mut key = vec![closed as i32, filled as i32];
        if points.len() <= 40 {
            key.extend(
                relative
                    .iter()
                    .flat_map(|p| [p.x, p.y].map(|v| (v * 512.).round() as i32)),
            );
            if let Some(path) = self.paths.get(&key) {
                return Ok(path.clone());
            }
        }
        let path = self.factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.BeginFigure(
            relative[0],
            if filled {
                D2D1_FIGURE_BEGIN_FILLED
            } else {
                D2D1_FIGURE_BEGIN_HOLLOW
            },
        );
        sink.AddLines(&relative[1..]);
        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        });
        sink.Close()?;
        if points.len() <= 40 {
            if self.paths.len() >= 256 {
                self.paths.clear();
            }
            self.paths.insert(key, path.clone());
        }
        Ok(path)
    }

    pub(super) unsafe fn draw(
        &mut self,
        target: &ID2D1RenderTarget,
        item: &Paint,
        origin: Point,
    ) -> Result<()> {
        match item {
            Paint::Rect {
                rect: bounds,
                radius,
                fill,
                stroke,
            } => {
                if let Some(points) = squircle(*bounds, *radius) {
                    let outline = Paint::polygon(points, *fill, *stroke);
                    return self.draw(target, &outline, origin);
                }
                let shape = D2D1_ROUNDED_RECT {
                    rect: rect(*bounds),
                    radiusX: *radius as f32,
                    radiusY: *radius as f32,
                };
                if let Some(c) = fill {
                    self.brush.SetColor(&color(*c));
                    if *radius > 0. {
                        target.FillRoundedRectangle(&shape, &self.brush);
                    } else {
                        target.FillRectangle(&shape.rect, &self.brush);
                    }
                }
                if let Some(line) = stroke {
                    let style = self.stroke(*line)?;
                    if *radius > 0. {
                        target.DrawRoundedRectangle(
                            &shape,
                            &self.brush,
                            line.width as f32,
                            style.as_ref(),
                        );
                    } else {
                        target.DrawRectangle(
                            &shape.rect,
                            &self.brush,
                            line.width as f32,
                            style.as_ref(),
                        );
                    }
                }
            }
            Paint::Circle {
                center,
                radius,
                fill,
                stroke,
            } => {
                let circle = D2D1_ELLIPSE {
                    point: point(*center),
                    radiusX: *radius as f32,
                    radiusY: *radius as f32,
                };
                if let Some(c) = fill {
                    self.brush.SetColor(&color(*c));
                    target.FillEllipse(&circle, &self.brush);
                }
                if let Some(line) = stroke {
                    let style = self.stroke(*line)?;
                    target.DrawEllipse(&circle, &self.brush, line.width as f32, style.as_ref());
                }
            }
            Paint::Text {
                rect,
                text,
                font,
                color: argb,
                halo,
            } => {
                if text.is_empty() {
                    return Ok(());
                }
                let line = self.text.layout(text, *font)?;
                let at = rect.center().offset(-line.width / 2., -line.height / 2.);
                if *halo {
                    self.brush.SetColor(&color(0xee000000));
                    target.DrawTextLayout(
                        point(at.offset(0.6, 0.9)),
                        &line.layout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                self.brush.SetColor(&color(*argb));
                target.DrawTextLayout(
                    point(at),
                    &line.layout,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            Paint::Path {
                points,
                closed,
                fill,
                stroke,
            } => {
                if points.len() < 2 {
                    return Ok(());
                }
                if points.len() == 2 && fill.is_none() {
                    if let Some(line) = stroke {
                        let style = self.stroke(*line)?;
                        target.DrawLine(
                            point(points[0]),
                            point(points[1]),
                            &self.brush,
                            line.width as f32,
                            style.as_ref(),
                        );
                    }
                    return Ok(());
                }
                let geom = self.path(points, *closed, fill.is_some())?;
                target.SetTransform(&transform(points[0].offset(origin.x, origin.y), 0., 1.));
                if let Some(c) = fill {
                    self.brush.SetColor(&color(*c));
                    target.FillGeometry(&geom, &self.brush, None);
                }
                if let Some(line) = stroke {
                    let style = self.stroke(*line)?;
                    target.DrawGeometry(&geom, &self.brush, line.width as f32, style.as_ref());
                }
                target.SetTransform(&transform(origin, 0., 1.));
            }
            Paint::Cone {
                center,
                angle,
                half_angle,
                radius,
            } => {
                let mut pts = [Point::default(); 21];
                for (i, p) in pts.iter_mut().skip(1).enumerate() {
                    let a = *half_angle * (2. * i as f64 / 19. - 1.);
                    *p = Point::new(a.cos(), a.sin());
                }
                let geom = self.path(&pts, true, true)?;
                target.SetTransform(&transform(
                    center.offset(origin.x, origin.y),
                    *angle,
                    *radius,
                ));
                target.FillGeometry(&geom, &self.cone, None);
                target.SetTransform(&transform(origin, 0., 1.));
            }
        }
        Ok(())
    }
}
