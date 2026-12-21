//! Widgets vectoriels custom GPU (`egui::Painter` sur backend `wgpu`) pour LeVigilant :
//! - Thème obsidienne / néon haute densité.
//! - Encodeur rotatif vectoriel à arc lumineux (`draw_rotary_encoder`).
//! - Oscilloscope à halo phosphore + badge limiteur (`draw_phosphor_scope`).
//! - Visualiseurs tactiques SNLE (`BRIDGE`, `SONAR`, `WATERFALL`, `ABYSS 3D`, `ORBITAL`, `RGB WAVE`).

use std::collections::VecDeque;
use std::f32::consts::PI;

use eframe::egui;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, Vec2};

pub const BG_OBSIDIAN: Color32 = Color32::from_rgb(6, 11, 17);
pub const PANEL_DARK: Color32 = Color32::from_rgb(11, 20, 30);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(28, 52, 72);
pub const NEON_MINT: Color32 = Color32::from_rgb(59, 245, 192);
pub const NEON_CYAN: Color32 = Color32::from_rgb(72, 198, 255);
pub const AMBER_GOLD: Color32 = Color32::from_rgb(245, 186, 68);
pub const NEON_MAGENTA: Color32 = Color32::from_rgb(240, 92, 158);
pub const ALERT_RED: Color32 = Color32::from_rgb(245, 78, 88);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(122, 152, 176);

/// Applique le thème console navale / SNLE LeVigilant (acier abyssal, chanfreins tactiques,
/// boutons rétro-éclairés façon pupitre de sous-marin et lueurs sonar).
pub fn apply_cyber_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_OBSIDIAN;
    visuals.window_fill = Color32::from_rgb(8, 16, 25);
    visuals.window_stroke = Stroke::new(1.2, Color32::from_rgb(36, 72, 98));
    visuals.window_corner_radius = CornerRadius::same(3);
    visuals.menu_corner_radius = CornerRadius::same(3);
    visuals.extreme_bg_color = Color32::from_rgb(4, 8, 13);
    visuals.faint_bg_color = Color32::from_rgb(13, 24, 35);

    visuals.widgets.noninteractive.bg_fill = PANEL_DARK;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(3);

    // Boutons tactiques de console navale (bords nets, acier sombre, liseré sonar)
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(15, 29, 43);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(13, 25, 37);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(36, 68, 92));
    visuals.widgets.inactive.corner_radius = CornerRadius::same(2);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(20, 42, 58);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(18, 38, 52);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2, NEON_MINT);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(2);

    visuals.widgets.active.bg_fill = Color32::from_rgb(18, 56, 54);
    visuals.widgets.active.bg_stroke = Stroke::new(1.5, NEON_MINT);
    visuals.widgets.active.corner_radius = CornerRadius::same(2);

    visuals.widgets.open.bg_fill = Color32::from_rgb(14, 36, 50);
    visuals.widgets.open.bg_stroke = Stroke::new(1.2, NEON_CYAN);
    visuals.widgets.open.corner_radius = CornerRadius::same(2);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(59, 245, 192, 46);
    visuals.selection.stroke = Stroke::new(1.2, NEON_MINT);

    ctx.set_visuals(visuals);
}

/// Dessine le logo vectoriel du sous-marin SNLE LeVigilant avec onde sonar pulsée au BPM.
pub fn draw_submarine_badge(ui: &mut egui::Ui, beat_phase: f32, playing: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(56.0, 26.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let c = Pos2::new(rect.left() + 21.0, rect.center().y + 1.0);

    // Onde sonar pulsée au rythme du beat (entièrement contenue dans le rect)
    let pulse = if playing {
        (1.0 - beat_phase).powf(2.0)
    } else {
        0.15
    };
    let ring_alpha = (30.0 + pulse * 140.0) as u8;
    let ring_r = 4.5 + beat_phase * 7.5;
    painter.circle_stroke(
        Pos2::new(c.x + 15.0, c.y),
        ring_r,
        Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(59, 245, 192, ring_alpha),
        ),
    );

    let hull_col = if playing { NEON_MINT } else { TEXT_MUTED };
    let accent = if playing { NEON_CYAN } else { BORDER_SUBTLE };

    // Coque fuselée du sous-marin (profil latéral SNLE)
    let hull = Rect::from_center_size(Pos2::new(c.x - 1.0, c.y + 2.0), Vec2::new(28.0, 8.5));
    painter.rect_filled(hull, 4.2, Color32::from_rgb(13, 24, 34));
    painter.rect_stroke(
        hull,
        4.2,
        Stroke::new(1.4, hull_col),
        egui::StrokeKind::Inside,
    );

    // Massif (kiosque) + périscope
    let sail = Rect::from_min_size(Pos2::new(c.x - 3.0, c.y - 7.5), Vec2::new(8.0, 6.0));
    painter.rect_filled(sail, 1.5, Color32::from_rgb(16, 30, 42));
    painter.rect_stroke(
        sail,
        1.5,
        Stroke::new(1.2, hull_col),
        egui::StrokeKind::Inside,
    );
    // Périscope
    painter.line_segment(
        [
            Pos2::new(c.x + 1.5, c.y - 7.5),
            Pos2::new(c.x + 1.5, c.y - 10.0),
        ],
        Stroke::new(1.2, AMBER_GOLD),
    );
    painter.line_segment(
        [
            Pos2::new(c.x + 1.5, c.y - 10.0),
            Pos2::new(c.x + 3.8, c.y - 10.0),
        ],
        Stroke::new(1.2, AMBER_GOLD),
    );

    // Gouvernail / empennage arrière
    painter.line_segment(
        [
            Pos2::new(c.x - 15.0, c.y - 2.0),
            Pos2::new(c.x - 15.0, c.y + 6.0),
        ],
        Stroke::new(1.5, accent),
    );
    // Hublot sonar proue lumineux
    painter.circle_filled(
        Pos2::new(c.x + 9.5, c.y + 2.0),
        1.7,
        Color32::from_rgba_unmultiplied(82, 185, 255, (120.0 + pulse * 135.0) as u8),
    );
}

/// Encodeur rotatif vectoriel avec indicateur et déclencheur **MIDI Learn** au clic droit.
/// Retourne `(valeur_changée, clic_droit)`.
#[allow(clippy::too_many_arguments)]
pub fn draw_rotary_encoder_learn(
    ui: &mut egui::Ui,
    slot_num: usize,
    label: &str,
    value: &mut f32,
    default_value: f32,
    accent: Color32,
    learning: bool,
    learned_cc: Option<u8>,
) -> (bool, bool) {
    let mut changed = false;
    let size = Vec2::new(98.0, 92.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let right_clicked = response.secondary_clicked();

    if response.dragged() {
        let delta = -response.drag_delta().y * 0.0055;
        let next = (*value + delta).clamp(0.0, 1.0);
        if (next - *value).abs() > f32::EPSILON {
            *value = next;
            changed = true;
        }
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1 {
            let next = (*value + scroll * 0.0012).clamp(0.0, 1.0);
            if (next - *value).abs() > f32::EPSILON {
                *value = next;
                changed = true;
            }
        }
    }
    if response.double_clicked() {
        *value = default_value.clamp(0.0, 1.0);
        changed = true;
    }

    let painter = ui.painter_at(rect);

    // Fond de cellule tactile
    let bg = if learning {
        Color32::from_rgb(38, 28, 12)
    } else if response.dragged() || response.hovered() {
        Color32::from_rgb(19, 28, 38)
    } else {
        PANEL_DARK
    };
    let border = if learning {
        AMBER_GOLD
    } else if response.dragged() {
        accent
    } else if response.hovered() {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 140)
    } else {
        BORDER_SUBTLE
    };
    painter.rect_filled(rect, 7.0, bg);
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(if learning { 1.8 } else { 1.0 }, border),
        egui::StrokeKind::Inside,
    );

    // En-tête slot (ex. E1 ou CC14  CUTOFF)
    let slot_tag = if let Some(cc) = learned_cc {
        format!("CC{cc}")
    } else {
        format!("E{slot_num}")
    };
    painter.text(
        Pos2::new(rect.left() + 7.0, rect.top() + 11.0),
        egui::Align2::LEFT_CENTER,
        slot_tag,
        FontId::monospace(9.0),
        if learning {
            AMBER_GOLD
        } else if learned_cc.is_some() {
            NEON_CYAN
        } else {
            TEXT_MUTED
        },
    );
    painter.text(
        Pos2::new(rect.right() - 7.0, rect.top() + 11.0),
        egui::Align2::RIGHT_CENTER,
        label,
        FontId::monospace(10.0),
        accent,
    );

    // Géométrie du cadran rotatif (270° : de 135° à 405°)
    let center = Pos2::new(rect.center().x, rect.top() + 48.0);
    let radius = 23.0;
    let start_angle = 0.75 * PI; // bas-gauche
    let sweep = 1.5 * PI; // 270 degrés
    let segments = 28;

    // Piste de fond
    let mut track_pts = Vec::with_capacity(segments + 1);
    for i in 0..=segments {
        let a = start_angle + sweep * (i as f32 / segments as f32);
        track_pts.push(Pos2::new(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }
    painter.add(Shape::line(
        track_pts,
        Stroke::new(3.2, Color32::from_rgb(31, 42, 54)),
    ));

    // Arc actif lumineux + halo
    let v = value.clamp(0.0, 1.0);
    let active_segs = ((segments as f32 * v).round() as usize).max(1);
    if v > 0.005 {
        let mut active_pts = Vec::with_capacity(active_segs + 1);
        for i in 0..=active_segs {
            let frac = (i as f32 / active_segs as f32) * v;
            let a = start_angle + sweep * frac;
            active_pts.push(Pos2::new(
                center.x + a.cos() * radius,
                center.y + a.sin() * radius,
            ));
        }
        let glow_col = if learning { AMBER_GOLD } else { accent };
        let glow = Color32::from_rgba_unmultiplied(glow_col.r(), glow_col.g(), glow_col.b(), 55);
        painter.add(Shape::line(active_pts.clone(), Stroke::new(6.5, glow)));
        painter.add(Shape::line(active_pts, Stroke::new(3.0, glow_col)));
    }

    // Corps central du manomètre / encodeur naval + graduations radiales
    for t in 0..=8 {
        let a = start_angle + sweep * (t as f32 / 8.0);
        let p0 = Pos2::new(center.x + a.cos() * 23.0, center.y + a.sin() * 23.0);
        let p1 = Pos2::new(center.x + a.cos() * 25.5, center.y + a.sin() * 25.5);
        painter.line_segment([p0, p1], Stroke::new(1.0, Color32::from_rgb(42, 72, 94)));
    }
    painter.circle_filled(center, 15.5, Color32::from_rgb(9, 17, 25));
    painter.circle_stroke(center, 15.5, Stroke::new(1.2, BORDER_SUBTLE));
    painter.circle_filled(center, 2.2, Color32::from_rgb(40, 74, 96));

    let needle_angle = start_angle + sweep * v;
    let p_in = Pos2::new(
        center.x + needle_angle.cos() * 5.0,
        center.y + needle_angle.sin() * 5.0,
    );
    let p_out = Pos2::new(
        center.x + needle_angle.cos() * 13.5,
        center.y + needle_angle.sin() * 13.5,
    );
    painter.line_segment(
        [p_in, p_out],
        Stroke::new(2.0, if learning { AMBER_GOLD } else { accent }),
    );

    // Valeur numérique en bas (ou indicateur LEARN)
    let readout = if learning {
        "LEARN".to_string()
    } else {
        format!("{:3.0}%", v * 100.0)
    };
    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 10.0),
        egui::Align2::CENTER_CENTER,
        readout,
        FontId::monospace(if learning { 9.5 } else { 10.5 }),
        if learning {
            AMBER_GOLD
        } else {
            Color32::from_rgb(215, 228, 240)
        },
    );

    let _ = response.on_hover_text("Glisser / molette · Double-clic reset · Clic droit MIDI Learn");

    (changed, right_clicked)
}

/// Métriques affichées en incrustation HUD dans l'oscilloscope.
pub struct ScopeView<'a> {
    pub width: f32,
    pub height: f32,
    pub scope_buf: &'a VecDeque<f32>,
    pub scope_window: usize,
    pub probe_label: &'a str,
    pub peak: f32,
    pub rms: f32,
    pub beat_phase: f32,
    pub limiter_active: bool,
}

/// Dessine l'oscilloscope temps réel avec halo phosphore, anneau sonar et HUD PK/RMS/CF/LIM.
pub fn draw_phosphor_scope(ui: &mut egui::Ui, view: ScopeView<'_>) {
    let ScopeView {
        width,
        height,
        scope_buf,
        scope_window,
        probe_label,
        peak,
        rms,
        beat_phase,
        limiter_active,
    } = view;
    let desired = Vec2::new(width.max(120.0), height.max(76.0));
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(6, 11, 16));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    // Graticule discret + réticule Sonar concentrique SNLE pulsé au BPM
    let grid_col = Color32::from_rgb(17, 27, 36);
    let sc = rect.center();
    let max_r = rect.height() * 0.46;
    for frac in [0.35f32, 0.68, 1.0] {
        painter.circle_stroke(
            sc,
            max_r * frac,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 245, 192, 16)),
        );
    }
    let ping_r = (beat_phase.fract() * max_r * 1.15).max(4.0);
    let ping_a = ((1.0 - beat_phase.fract()).powf(1.8) * 34.0) as u8;
    if ping_a > 2 {
        painter.circle_stroke(
            sc,
            ping_r,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 245, 192, ping_a)),
        );
    }

    for i in 1..4 {
        let y = rect.top() + rect.height() * (i as f32 / 4.0);
        let stroke = if i == 2 {
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(72, 198, 255, 36))
        } else {
            Stroke::new(1.0, grid_col)
        };
        painter.line_segment(
            [
                Pos2::new(rect.left() + 2.0, y),
                Pos2::new(rect.right() - 2.0, y),
            ],
            stroke,
        );
    }
    for i in 1..8 {
        let x = rect.left() + rect.width() * (i as f32 / 8.0);
        painter.line_segment(
            [
                Pos2::new(x, rect.top() + 2.0),
                Pos2::new(x, rect.bottom() - 2.0),
            ],
            Stroke::new(1.0, grid_col),
        );
    }

    // Repères dB discrets sur le bord gauche
    if rect.height() >= 96.0 {
        let cy = rect.center().y;
        let hh = rect.height() * 0.41;
        painter.text(
            Pos2::new(rect.left() + 5.0, cy - hh),
            egui::Align2::LEFT_CENTER,
            "0",
            FontId::monospace(7.5),
            Color32::from_rgb(68, 92, 112),
        );
        painter.text(
            Pos2::new(rect.left() + 5.0, cy - hh * 0.5),
            egui::Align2::LEFT_CENTER,
            "-6",
            FontId::monospace(7.5),
            Color32::from_rgb(68, 92, 112),
        );
        painter.text(
            Pos2::new(rect.left() + 5.0, cy + 2.0),
            egui::Align2::LEFT_CENTER,
            "-inf",
            FontId::monospace(7.2),
            Color32::from_rgb(56, 78, 96),
        );
    }

    // Trigger montant sur passage à zéro
    let len = scope_buf.len();
    if len >= scope_window + 2 {
        let search_limit = len - scope_window;
        let mut start_idx = search_limit / 2;
        for i in 1..search_limit {
            if scope_buf[i - 1] <= 0.0 && scope_buf[i] > 0.0 {
                start_idx = i;
                break;
            }
        }

        let center_y = rect.center().y;
        let half_h = rect.height() * 0.40;
        let mut points = Vec::with_capacity(scope_window);
        let fill_col = Color32::from_rgba_unmultiplied(40, 210, 175, 22);
        let fill_step = (scope_window / 96).max(1);
        for i in 0..scope_window {
            let s = scope_buf[start_idx + i].clamp(-1.0, 1.0);
            let x = rect.left() + (i as f32 / (scope_window - 1) as f32) * rect.width();
            let y = center_y - s * half_h;
            points.push(Pos2::new(x, y));
            if i % fill_step == 0 && s.abs() > 0.015 {
                painter.line_segment(
                    [Pos2::new(x, center_y), Pos2::new(x, y)],
                    Stroke::new(2.0, fill_col),
                );
            }
        }

        // Double passe : halo phosphore doux + trace centrale nette
        let bloom = Color32::from_rgba_unmultiplied(59, 245, 192, 46);
        painter.add(Shape::line(points.clone(), Stroke::new(5.2, bloom)));
        painter.add(Shape::line(points, Stroke::new(1.65, NEON_MINT)));
    }

    // HUD incrusté en haut de l'oscilloscope
    let peak_db = if peak > 1e-6 {
        20.0 * peak.log10()
    } else {
        -96.0
    };
    let rms_db = if rms > 1e-6 {
        20.0 * rms.log10()
    } else {
        -96.0
    };
    let crest_db = (peak_db - rms_db).clamp(0.0, 48.0);

    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 11.0),
        egui::Align2::LEFT_CENTER,
        format!("SCOPE // {probe_label}"),
        FontId::monospace(9.5),
        NEON_CYAN,
    );
    if rect.width() >= 340.0 {
        painter.text(
            Pos2::new(rect.right() - 56.0, rect.top() + 11.0),
            egui::Align2::RIGHT_CENTER,
            format!("PK {peak_db:+.1}  RMS {rms_db:+.1}  CF +{crest_db:.1} dB"),
            FontId::monospace(8.8),
            TEXT_MUTED,
        );
    } else {
        painter.text(
            Pos2::new(rect.right() - 54.0, rect.top() + 11.0),
            egui::Align2::RIGHT_CENTER,
            format!("PK {peak_db:+.1}"),
            FontId::monospace(8.8),
            TEXT_MUTED,
        );
    }

    // Badge Limiteur Sécurité (-1 dBFS)
    let lim_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 48.0, rect.top() + 4.0),
        Vec2::new(40.0, 14.0),
    );
    let (lim_bg, lim_fg) = if limiter_active {
        (
            Color32::from_rgba_unmultiplied(245, 190, 75, 68),
            AMBER_GOLD,
        )
    } else {
        (
            Color32::from_rgb(16, 23, 31),
            Color32::from_rgb(72, 92, 112),
        )
    };
    painter.rect_filled(lim_rect, 3.0, lim_bg);
    painter.text(
        lim_rect.center(),
        egui::Align2::CENTER_CENTER,
        "LIM",
        FontId::monospace(8.8),
        lim_fg,
    );
}

/// Compact FM-1 ready rotary encoder with custom musical value readout (e.g. `16 ST`, `4 HIT`, `+2`, `100%`).
pub fn draw_euclid_knob(
    ui: &mut egui::Ui,
    slot_num: usize,
    label: &str,
    value_text: &str,
    value: &mut f32,
    default_value: f32,
    accent: Color32,
) -> bool {
    let mut changed = false;
    let size = Vec2::new(82.0, 84.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    if response.dragged() {
        let delta = -response.drag_delta().y * 0.006;
        let next = (*value + delta).clamp(0.0, 1.0);
        if (next - *value).abs() > f32::EPSILON {
            *value = next;
            changed = true;
        }
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1 {
            let next = (*value + scroll * 0.0014).clamp(0.0, 1.0);
            if (next - *value).abs() > f32::EPSILON {
                *value = next;
                changed = true;
            }
        }
    }
    if response.double_clicked() {
        *value = default_value.clamp(0.0, 1.0);
        changed = true;
    }

    let painter = ui.painter_at(rect);
    let bg = if response.dragged() || response.hovered() {
        Color32::from_rgb(18, 28, 38)
    } else {
        PANEL_DARK
    };
    let border = if response.dragged() {
        accent
    } else if response.hovered() {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 145)
    } else {
        BORDER_SUBTLE
    };
    painter.rect_filled(rect, 6.0, bg);
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );

    painter.text(
        Pos2::new(rect.left() + 6.0, rect.top() + 10.0),
        egui::Align2::LEFT_CENTER,
        format!("E{slot_num}"),
        FontId::monospace(8.5),
        TEXT_MUTED,
    );
    painter.text(
        Pos2::new(rect.right() - 6.0, rect.top() + 10.0),
        egui::Align2::RIGHT_CENTER,
        label,
        FontId::monospace(9.0),
        accent,
    );

    let center = Pos2::new(rect.center().x, rect.top() + 44.0);
    let radius = 20.0;
    let start_angle = 0.75 * PI;
    let sweep = 1.5 * PI;
    let segments = 24;

    let mut track_pts = Vec::with_capacity(segments + 1);
    for i in 0..=segments {
        let a = start_angle + sweep * (i as f32 / segments as f32);
        track_pts.push(Pos2::new(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }
    painter.add(Shape::line(
        track_pts,
        Stroke::new(3.5, Color32::from_rgb(30, 42, 54)),
    ));

    let v = value.clamp(0.0, 1.0);
    let active_segs = ((v * segments as f32).round() as usize).max(1);
    if v > 0.005 {
        let mut active_pts = Vec::with_capacity(active_segs + 1);
        for i in 0..=active_segs {
            let frac = (i as f32 / segments as f32).min(v);
            let a = start_angle + sweep * frac;
            active_pts.push(Pos2::new(
                center.x + a.cos() * radius,
                center.y + a.sin() * radius,
            ));
        }
        let glow = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 60);
        painter.add(Shape::line(active_pts.clone(), Stroke::new(6.0, glow)));
        painter.add(Shape::line(active_pts, Stroke::new(3.0, accent)));
    }

    painter.circle_filled(center, 12.0, Color32::from_rgb(12, 18, 25));
    painter.circle_stroke(
        center,
        12.0,
        Stroke::new(1.0, Color32::from_rgb(34, 48, 62)),
    );
    let needle_a = start_angle + sweep * v;
    let tip = Pos2::new(
        center.x + needle_a.cos() * (radius - 4.0),
        center.y + needle_a.sin() * (radius - 4.0),
    );
    painter.line_segment([center, tip], Stroke::new(2.0, accent));

    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 10.0),
        egui::Align2::CENTER_CENTER,
        value_text,
        FontId::monospace(9.5),
        Color32::from_rgb(225, 236, 246),
    );

    changed
}

/// Single layer descriptor for the stacked circular Euclidean groove radar.
#[derive(Clone, Copy)]
pub struct EuclidLayer<'a> {
    pub name: &'a str,
    pub mask: u16,
    pub steps: u8,
    pub color: Color32,
    pub prominent: bool,
}

/// Stacked circular Euclidean groove visualizer (inspired by geometric beat-clock radars):
/// - Displays `1.0..4.4` beat subdivisions around the perimeter (for 16 steps) or `1..N`.
/// - Connects active hits for each layer with glowing neon polygons (soft fill + 3-layer bloom).
/// - Sweeps a smooth white clock hand synchronized to `cur_step` + `beat_phase`.
/// - Highlights stacked hit collisions with concentric glow rings on the perimeter.
/// - Returns `Some(step_idx)` when the user clicks near a perimeter step dot.
pub fn draw_euclid_stack_radar(
    ui: &mut egui::Ui,
    size: f32,
    bar_steps: u8,
    layers: &[EuclidLayer<'_>],
    cur_step: usize,
    beat_phase: f32,
    playing: bool,
) -> Option<usize> {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let n = (bar_steps.clamp(2, 16)) as usize;
    let radius = (size * 0.34).max(34.0);

    painter.rect_filled(rect, 6.0, Color32::from_rgb(7, 11, 16));
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, Color32::from_rgb(26, 48, 62)),
        egui::StrokeKind::Inside,
    );

    // Subtle concentric sonar guide rings
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(1.0, Color32::from_rgb(28, 48, 62)),
    );
    painter.circle_stroke(
        center,
        radius * 0.52,
        Stroke::new(0.7, Color32::from_rgb(16, 29, 39)),
    );

    let step_pos_on = |i: usize, total: usize| -> Pos2 {
        let ang = -std::f32::consts::FRAC_PI_2 + (i as f32 / total as f32) * std::f32::consts::TAU;
        Pos2::new(center.x + ang.cos() * radius, center.y + ang.sin() * radius)
    };

    // Crisp perimeter beat/subdivision labels
    const LABELS_16: [&str; 16] = [
        "1.0", "1.2", "1.3", "1.4", "2.0", "2.2", "2.3", "2.4", "3.0", "3.2", "3.3", "3.4", "4.0",
        "4.2", "4.3", "4.4",
    ];
    let label_r = radius + 16.5;
    for (i, label_16) in LABELS_16.iter().enumerate().take(n) {
        let ang = -std::f32::consts::FRAC_PI_2 + (i as f32 / n as f32) * std::f32::consts::TAU;
        let lp = Pos2::new(
            center.x + ang.cos() * label_r,
            center.y + ang.sin() * label_r,
        );
        let is_downbeat = if n == 16 { i.is_multiple_of(4) } else { i == 0 };
        let lbl_col = if is_downbeat {
            Color32::from_rgb(235, 245, 255)
        } else {
            Color32::from_rgb(108, 130, 148)
        };
        let txt = if n == 16 {
            *label_16
        } else {
            // Static slice avoids heap allocation inside draw loop for common lengths
            match i {
                0 => "1",
                1 => "2",
                2 => "3",
                3 => "4",
                4 => "5",
                5 => "6",
                6 => "7",
                7 => "8",
                8 => "9",
                9 => "10",
                10 => "11",
                11 => "12",
                12 => "13",
                13 => "14",
                14 => "15",
                _ => "16",
            }
        };
        painter.text(
            lp,
            egui::Align2::CENTER_CENTER,
            txt,
            FontId::monospace(if is_downbeat { 9.0 } else { 7.5 }),
            lbl_col,
        );

        // Inactive tick dot on perimeter ring
        let p = step_pos_on(i, n);
        painter.circle_filled(p, 1.7, Color32::from_rgb(44, 62, 76));
    }

    // Wireframe-only polygons (no interior fill so the center always stays clean deep dark!)
    let dense = layers.iter().filter(|l| l.prominent).count() > 3;
    for pass_prominent in [false, true] {
        for layer in layers.iter().filter(|l| l.prominent == pass_prominent) {
            let ln = (layer.steps.clamp(2, 16)) as usize;
            let mut active_pts: Vec<Pos2> = Vec::with_capacity(ln);
            for i in 0..ln {
                if (layer.mask & (1u16 << i)) != 0 {
                    active_pts.push(step_pos_on(i, ln));
                }
            }
            if active_pts.len() >= 2 {
                let (w_halo, a_halo, w_core, a_core) = if layer.prominent {
                    if dense {
                        (2.6, 22u8, 1.25, 195u8)
                    } else {
                        (3.4, 36u8, 1.55, 225u8)
                    }
                } else {
                    (2.0, 10u8, 1.0, 48u8)
                };
                let c_halo = Color32::from_rgba_unmultiplied(
                    layer.color.r(),
                    layer.color.g(),
                    layer.color.b(),
                    a_halo,
                );
                let c_core = Color32::from_rgba_unmultiplied(
                    layer.color.r(),
                    layer.color.g(),
                    layer.color.b(),
                    a_core,
                );
                let seg_count = if active_pts.len() == 2 {
                    1
                } else {
                    active_pts.len()
                };
                for k in 0..seg_count {
                    let a = active_pts[k];
                    let b = active_pts[(k + 1) % active_pts.len()];
                    painter.line_segment([a, b], Stroke::new(w_halo, c_halo));
                    painter.line_segment([a, b], Stroke::new(w_core, c_core));
                }
            }
        }
    }

    // Smooth sweeping clock hand (playhead needle)
    let ph = cur_step % n;
    let step_frac = if playing {
        (beat_phase * 4.0).fract()
    } else {
        0.0
    };
    let smooth_idx = (ph as f32 + step_frac) / (n as f32);
    let hand_ang = -std::f32::consts::FRAC_PI_2 + smooth_idx * std::f32::consts::TAU;
    let hand_end = Pos2::new(
        center.x + hand_ang.cos() * radius,
        center.y + hand_ang.sin() * radius,
    );
    painter.line_segment(
        [center, hand_end],
        Stroke::new(3.2, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
    );
    painter.line_segment(
        [center, hand_end],
        Stroke::new(1.6, Color32::from_rgba_unmultiplied(240, 248, 255, 230)),
    );
    painter.circle_filled(center, 2.8, Color32::from_rgb(240, 248, 255));

    // Compact crisp active hit dots on perimeter (tight concentric rings, never covering 1.0..4.4 labels)
    let mut step_hits = [0u8; 16];
    for layer in layers {
        if !layer.prominent {
            continue;
        }
        let ln = (layer.steps.clamp(2, 16)) as usize;
        for i in 0..ln {
            if (layer.mask & (1u16 << i)) == 0 {
                continue;
            }
            let p = step_pos_on(i, ln);
            let slot_idx = i.min(15);
            let stack_depth = step_hits[slot_idx];
            step_hits[slot_idx] = stack_depth.saturating_add(1);
            let is_now = playing && ln == n && i == ph;

            if stack_depth > 0 {
                let ring_r = 4.8 + (stack_depth.min(2) as f32) * 1.5;
                let ring_col = Color32::from_rgba_unmultiplied(
                    layer.color.r(),
                    layer.color.g(),
                    layer.color.b(),
                    150,
                );
                painter.circle_stroke(p, ring_r, Stroke::new(1.1, ring_col));
            } else {
                let halo = Color32::from_rgba_unmultiplied(
                    layer.color.r(),
                    layer.color.g(),
                    layer.color.b(),
                    42,
                );
                painter.circle_filled(p, 5.4, halo);
                let core_r = if is_now { 4.4 } else { 3.2 };
                let core_col = if is_now {
                    Color32::WHITE
                } else {
                    Color32::from_rgb(
                        layer.color.r().saturating_add(28),
                        layer.color.g().saturating_add(28),
                        layer.color.b().saturating_add(28),
                    )
                };
                painter.circle_filled(p, core_r, core_col);
            }
        }
    }

    // Subtle footer hint inside card if isolated single layer
    if layers.iter().filter(|l| l.prominent).count() == 1
        && let Some(active_l) = layers.iter().find(|l| l.prominent)
    {
        painter.text(
            Pos2::new(rect.left() + 8.0, rect.top() + 9.0),
            egui::Align2::LEFT_CENTER,
            active_l.name,
            FontId::monospace(8.5),
            active_l.color,
        );
    }

    // Interactive click: toggle nearest perimeter step dot within 16 px
    if resp.clicked()
        && let Some(click_pos) = resp.interact_pointer_pos()
    {
        let mut best: Option<(usize, f32)> = None;
        for i in 0..n {
            let d = click_pos.distance(step_pos_on(i, n));
            if d <= 16.0 && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        return best.map(|(i, _)| i);
    }
    None
}

/// Dessine un connecteur de flux animé entre deux cartes du graphe DAG.
pub fn draw_cable_connector(ui: &mut egui::Ui, energy: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(26.0, 58.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let y = rect.center().y;
    let p0 = Pos2::new(rect.left(), y);
    let p1 = Pos2::new(rect.right(), y);

    let e = energy.clamp(0.0, 1.0);
    let glow =
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (35.0 + e * 120.0) as u8);
    let core =
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (110.0 + e * 145.0) as u8);

    painter.line_segment([p0, p1], Stroke::new(5.0, glow));
    painter.line_segment([p0, p1], Stroke::new(1.8, core));

    // Flèche directionnelle
    let tip = Pos2::new(rect.right() - 2.0, y);
    painter.line_segment(
        [Pos2::new(tip.x - 5.0, y - 4.0), tip],
        Stroke::new(1.6, core),
    );
    painter.line_segment(
        [Pos2::new(tip.x - 5.0, y + 4.0), tip],
        Stroke::new(1.6, core),
    );
}

/// Calcule 32 bandes logarithmiques (55 Hz .. 14 kHz) via filtre de Goertzel sur une fenêtre audio.
pub fn compute_spectrum_32(scope_buf: &VecDeque<f32>, sample_rate: f32, out_bands: &mut [f32; 32]) {
    let n = 256usize;
    if scope_buf.len() < n {
        return;
    }
    let start = scope_buf.len() - n;

    for (b, slot) in out_bands.iter_mut().enumerate() {
        let frac = b as f32 / 31.0;
        let freq = 55.0 * (250.0f32).powf(frac);
        let w = 2.0 * PI * freq / sample_rate;
        let coeff = 2.0 * w.cos();
        let mut s_prev = 0.0f32;
        let mut s_prev2 = 0.0f32;

        for i in 0..n {
            let win = 0.5 * (1.0 - (2.0 * PI * i as f32 / (n - 1) as f32).cos());
            let x = scope_buf[start + i] * win;
            let s = x + coeff * s_prev - s_prev2;
            s_prev2 = s_prev;
            s_prev = s;
        }
        let power = (s_prev2 * s_prev2 + s_prev * s_prev - coeff * s_prev * s_prev2).max(0.0);
        let mag = (power.sqrt() / (n as f32 * 0.25)).clamp(0.0, 1.5);
        let norm = ((1.0 + mag * 14.0).ln() / (1.0 + 14.0f32).ln()).clamp(0.0, 1.0);
        *slot = if norm > *slot {
            *slot * 0.35 + norm * 0.65
        } else {
            *slot * 0.84 + norm * 0.16
        };
    }
}

/// Dessine l'analyseur de spectre 32 bandes temps réel avec crêtes retombantes.
pub fn draw_spectrum_32(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    bands: &[f32; 32],
    peaks: &[f32; 32],
) {
    let desired = Vec2::new(width.max(120.0), height.max(82.0));
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(6, 11, 16));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let pad_x = 10.0;
    let pad_top = 22.0;
    let pad_bot = 16.0;
    let plot_w = (rect.width() - pad_x * 2.0).max(16.0);
    let plot_h = (rect.height() - pad_top - pad_bot).max(16.0);
    let base_y = rect.bottom() - pad_bot;
    let bar_step = plot_w / 32.0;
    let bar_w = (bar_step - 2.2).max(2.0);

    // Lignes de référence horizontales (-6, -18, -36 dB)
    for (frac, lbl) in [(0.82f32, "-6"), (0.52f32, "-18"), (0.24f32, "-36")] {
        let y = base_y - frac * plot_h;
        painter.line_segment(
            [
                Pos2::new(rect.left() + pad_x, y),
                Pos2::new(rect.right() - pad_x, y),
            ],
            Stroke::new(1.0, Color32::from_rgb(17, 27, 36)),
        );
        painter.text(
            Pos2::new(rect.right() - pad_x - 1.0, y - 5.0),
            egui::Align2::RIGHT_CENTER,
            lbl,
            FontId::monospace(6.8),
            Color32::from_rgb(56, 78, 96),
        );
    }

    // Barres LED segmentées + enveloppe lumineuse + peak-hold
    let mut env_pts = Vec::with_capacity(32);
    let seg_h = 4.0f32;
    let seg_gap = 1.4f32;
    for (i, (&band, &peak)) in bands.iter().zip(peaks.iter()).enumerate() {
        let v = band.clamp(0.0, 1.0);
        let p = peak.clamp(0.0, 1.0);
        let x = rect.left() + pad_x + i as f32 * bar_step;
        let h = v * plot_h;
        let col = if i < 8 {
            NEON_MINT
        } else if i < 20 {
            NEON_CYAN
        } else {
            AMBER_GOLD
        };

        env_pts.push(Pos2::new(x + bar_w * 0.5, base_y - h));

        if h > 1.5 {
            let mut cur_y = base_y;
            while cur_y - seg_h >= base_y - h {
                let height_frac = ((base_y - cur_y) / plot_h).clamp(0.0, 1.0);
                let alpha = (115.0 + height_frac * 125.0) as u8;
                let seg_rect =
                    Rect::from_min_size(Pos2::new(x, cur_y - seg_h), Vec2::new(bar_w, seg_h));
                painter.rect_filled(
                    seg_rect,
                    0.8,
                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha),
                );
                cur_y -= seg_h + seg_gap;
            }
        }

        let py = base_y - p * plot_h;
        painter.line_segment(
            [Pos2::new(x, py), Pos2::new(x + bar_w, py)],
            Stroke::new(1.5, Color32::from_rgb(232, 244, 255)),
        );
    }

    if env_pts.len() >= 2 {
        painter.add(Shape::line(
            env_pts.clone(),
            Stroke::new(3.0, Color32::from_rgba_unmultiplied(59, 245, 192, 32)),
        ));
        painter.add(Shape::line(
            env_pts,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(210, 250, 242, 165)),
        ));
    }

    // Repères de fréquences en bas
    for (idx, lbl) in [
        (1usize, "40Hz"),
        (7, "120Hz"),
        (13, "350Hz"),
        (19, "1k"),
        (25, "3k"),
        (30, "10k"),
    ] {
        let fx = rect.left() + pad_x + (idx as f32 + 0.5) * bar_step;
        painter.text(
            Pos2::new(fx, rect.bottom() - 7.5),
            egui::Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(7.5),
            Color32::from_rgb(90, 118, 140),
        );
    }

    // Titre + Balance énergétique 3 bandes (SUB / MID / AIR)
    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 10.5),
        egui::Align2::LEFT_CENTER,
        "SPECTRUM // 32-BAND LOG",
        FontId::monospace(9.5),
        NEON_CYAN,
    );

    if rect.width() >= 340.0 {
        let sub = (bands[..6].iter().sum::<f32>() / 6.0).clamp(0.0, 1.0);
        let mid = (bands[6..20].iter().sum::<f32>() / 14.0).clamp(0.0, 1.0);
        let air = (bands[20..].iter().sum::<f32>() / 12.0).clamp(0.0, 1.0);
        let mut bx = rect.right() - 196.0;
        for (lbl, val, col) in [
            ("SUB", sub, NEON_MINT),
            ("MID", mid, NEON_CYAN),
            ("AIR", air, AMBER_GOLD),
        ] {
            painter.text(
                Pos2::new(bx, rect.top() + 10.5),
                egui::Align2::LEFT_CENTER,
                lbl,
                FontId::monospace(7.8),
                col,
            );
            let track =
                Rect::from_min_size(Pos2::new(bx + 21.0, rect.top() + 7.5), Vec2::new(34.0, 6.0));
            painter.rect_filled(track, 1.5, Color32::from_rgb(16, 26, 36));
            if val > 0.01 {
                let fill = Rect::from_min_size(track.min, Vec2::new(34.0 * val, 6.0));
                painter.rect_filled(fill, 1.5, col);
            }
            bx += 64.0;
        }
    }
}

/// Radar tactique SNLE circulaire : balayage sonar synchronisé au BPM, anneau FFT radial 32 bandes
/// et figure de Lissajous / Phase XY en quadrature au centre.
pub fn draw_sonar_phase_scope(
    ui: &mut egui::Ui,
    size: Vec2,
    scope_buf: &VecDeque<f32>,
    bands: &[f32; 32],
    beat_phase: f32,
    playing: bool,
    peak: f32,
) {
    let desired = Vec2::new(size.x.max(110.0), size.y.max(110.0));
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(5, 10, 15));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let center = Pos2::new(rect.center().x, rect.center().y + 6.0);
    let max_r = (rect.width().min(rect.height() - 18.0) * 0.42).max(32.0);
    let ring_r = max_r * 0.80;

    // Disque radar profond + 3 anneaux de portée + 8 relèvements
    painter.circle_filled(center, ring_r, Color32::from_rgb(7, 15, 22));
    for frac in [0.33f32, 0.66, 1.0] {
        painter.circle_stroke(
            center,
            ring_r * frac,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 245, 192, 28)),
        );
    }
    for k in 0..8 {
        let a = (k as f32 / 8.0) * (2.0 * PI);
        let p_end = Pos2::new(center.x + a.cos() * ring_r, center.y + a.sin() * ring_r);
        painter.line_segment(
            [center, p_end],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(72, 198, 255, 20)),
        );
    }

    // Graduations cardinales (0 / 90 / 180 / 270)
    for (ang, txt) in [
        (-PI * 0.5, "0"),
        (0.0, "90"),
        (PI * 0.5, "180"),
        (PI, "270"),
    ] {
        let p = Pos2::new(
            center.x + ang.cos() * (max_r + 6.5),
            center.y + ang.sin() * (max_r + 6.5),
        );
        if rect.contains(p) {
            painter.text(
                p,
                egui::Align2::CENTER_CENTER,
                txt,
                FontId::monospace(6.8),
                Color32::from_rgb(78, 108, 130),
            );
        }
    }

    // Faisceau sonar balayant au BPM avec traînée phosphore 6 pas
    let sweep_a = beat_phase.fract() * (2.0 * PI) - PI * 0.5;
    if playing {
        for trail in (0..6).rev() {
            let ta = sweep_a - trail as f32 * 0.11;
            let alpha = (95 - trail * 15).max(8) as u8;
            let width = if trail == 0 { 1.8 } else { 2.6 };
            let end = Pos2::new(center.x + ta.cos() * ring_r, center.y + ta.sin() * ring_r);
            painter.line_segment(
                [center, end],
                Stroke::new(width, Color32::from_rgba_unmultiplied(59, 245, 192, alpha)),
            );
        }
    }

    // Anneau FFT radial 32 bandes autour du radar
    for (i, &band) in bands.iter().enumerate() {
        let v = band.clamp(0.0, 1.0);
        if v < 0.015 {
            continue;
        }
        let a = (i as f32 / 32.0) * (2.0 * PI) - PI * 0.5;
        let col = if i < 8 {
            NEON_MINT
        } else if i < 20 {
            NEON_CYAN
        } else {
            AMBER_GOLD
        };
        let r0 = ring_r + 1.5;
        let r1 = r0 + v * (max_r * 0.28);
        painter.line_segment(
            [
                Pos2::new(center.x + a.cos() * r0, center.y + a.sin() * r0),
                Pos2::new(center.x + a.cos() * r1, center.y + a.sin() * r1),
            ],
            Stroke::new(2.2, col),
        );
    }

    // Figure de Lissajous / Phase XY en quadrature (s[i], s[i - 16])
    let len = scope_buf.len();
    if len > 180 {
        let count = 160;
        let start = len - count;
        let scale = ring_r * 0.88 / peak.clamp(0.32, 1.0);
        let mut pts = Vec::with_capacity(count);
        for k in 0..count {
            let idx = start + k;
            let sx = scope_buf[idx].clamp(-1.0, 1.0);
            let sy = scope_buf[idx - 16].clamp(-1.0, 1.0);
            let x = (sx - sy) * 0.707;
            let y = (sx + sy) * 0.707;
            pts.push(Pos2::new(
                center.x + (x * scale).clamp(-ring_r * 0.96, ring_r * 0.96),
                center.y - (y * scale).clamp(-ring_r * 0.96, ring_r * 0.96),
            ));
        }
        painter.add(Shape::line(
            pts.clone(),
            Stroke::new(3.4, Color32::from_rgba_unmultiplied(72, 198, 255, 42)),
        ));
        painter.add(Shape::line(
            pts,
            Stroke::new(1.2, Color32::from_rgba_unmultiplied(150, 255, 225, 215)),
        ));
    }

    painter.circle_filled(center, 2.0, NEON_MINT);
    painter.text(
        Pos2::new(rect.left() + 9.0, rect.top() + 10.5),
        egui::Align2::LEFT_CENTER,
        "SONAR // PHASE XY",
        FontId::monospace(8.8),
        NEON_MINT,
    );
}

/// Spectrogramme passif façon sonar LOFAR de sous-marin (64 lignes × 32 bandes log).
pub fn draw_sonar_waterfall(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    history: &VecDeque<[f32; 32]>,
) {
    let desired = Vec2::new(width.max(120.0), height.max(96.0));
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(4, 9, 14));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let pad_x = 10.0;
    let pad_top = 22.0;
    let pad_bot = 16.0;
    let plot_w = (rect.width() - pad_x * 2.0).max(16.0);
    let plot_h = (rect.height() - pad_top - pad_bot).max(16.0);
    let rows = 64usize;
    let cell_w = plot_w / 32.0;
    let cell_h = plot_h / rows as f32;

    let sonar_ramp = |v: f32| -> Color32 {
        let t = v.clamp(0.0, 1.0);
        if t < 0.25 {
            let k = t / 0.25;
            Color32::from_rgb(
                (6.0 + k * 8.0) as u8,
                (18.0 + k * 70.0) as u8,
                (30.0 + k * 66.0) as u8,
            )
        } else if t < 0.55 {
            let k = (t - 0.25) / 0.30;
            Color32::from_rgb(
                (14.0 + k * 45.0) as u8,
                (88.0 + k * 145.0) as u8,
                (96.0 + k * 96.0) as u8,
            )
        } else if t < 0.80 {
            let k = (t - 0.55) / 0.25;
            Color32::from_rgb(
                (59.0 + k * 186.0) as u8,
                (233.0 - k * 45.0) as u8,
                (192.0 - k * 124.0) as u8,
            )
        } else {
            let k = (t - 0.80) / 0.20;
            Color32::from_rgb(
                (245.0 + k * 10.0) as u8,
                (188.0 + k * 62.0) as u8,
                (68.0 + k * 172.0) as u8,
            )
        }
    };

    // Ligne la plus récente en haut, défilement vers le bas
    for (row_idx, bands) in history.iter().rev().take(rows).enumerate() {
        let y = rect.top() + pad_top + row_idx as f32 * cell_h;
        for (col_idx, &val) in bands.iter().enumerate() {
            if val < 0.03 {
                continue;
            }
            let x = rect.left() + pad_x + col_idx as f32 * cell_w;
            let cell = Rect::from_min_size(
                Pos2::new(x, y),
                Vec2::new((cell_w - 0.6).max(1.0), (cell_h + 0.3).max(1.0)),
            );
            painter.rect_filled(cell, 0.0, sonar_ramp(val));
        }
    }

    // Lignes temporelles discrètes
    for r in [16usize, 32, 48] {
        let y = rect.top() + pad_top + r as f32 * cell_h;
        painter.line_segment(
            [
                Pos2::new(rect.left() + pad_x, y),
                Pos2::new(rect.right() - pad_x, y),
            ],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 180, 210, 20)),
        );
    }

    // Axe des fréquences en bas
    for (idx, lbl) in [
        (1usize, "40Hz"),
        (7, "120Hz"),
        (13, "350Hz"),
        (19, "1k"),
        (25, "3k"),
        (30, "10k"),
    ] {
        let fx = rect.left() + pad_x + (idx as f32 + 0.5) * cell_w;
        painter.text(
            Pos2::new(fx, rect.bottom() - 7.5),
            egui::Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(7.5),
            Color32::from_rgb(90, 118, 140),
        );
    }

    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 10.5),
        egui::Align2::LEFT_CENTER,
        "LOFAR // SONAR WATERFALL",
        FontId::monospace(9.5),
        AMBER_GOLD,
    );
    painter.text(
        Pos2::new(rect.right() - 10.0, rect.top() + 10.5),
        egui::Align2::RIGHT_CENTER,
        format!("{} FRAMES", history.len()),
        FontId::monospace(8.2),
        TEXT_MUTED,
    );
}

/// Barre horizontale tactique de 6 mini-vu-mètres cliquables pour sonder instantanément
/// `MASTER`, `SEQ`, `LEAD`, `CHRD`, `DRUM` ou `FX` sur le scope & sonar.
pub fn draw_bus_probe_meters(
    ui: &mut egui::Ui,
    width: f32,
    node_peaks: &[f32; 8],
    active_probe: Option<usize>,
    muted: &[bool; 8],
) -> Option<Option<usize>> {
    const ITEMS: [(Option<usize>, &str, Color32); 6] = [
        (None, "MASTER", NEON_MINT),
        (Some(0), "SEQ", NEON_CYAN),
        (Some(1), "LEAD", NEON_MINT),
        (Some(2), "CHRD", Color32::from_rgb(138, 156, 255)),
        (Some(3), "DRUM", NEON_MAGENTA),
        (Some(4), "FX", AMBER_GOLD),
    ];

    let mut picked: Option<Option<usize>> = None;
    let gap = 5.0;
    let total_w = width.max(240.0);
    let cell_w = ((total_w - gap * (ITEMS.len() as f32 - 1.0)) / ITEMS.len() as f32).max(40.0);
    let cell_h = 28.0;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (target, label, col) in ITEMS {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(cell_w, cell_h), Sense::click());
            let painter = ui.painter_at(rect);
            let is_active = active_probe == target;
            let is_muted = target.is_some_and(|n| muted[n]);
            let level = match target {
                None => node_peaks
                    .iter()
                    .take(5)
                    .copied()
                    .fold(0.0f32, f32::max)
                    .clamp(0.0, 1.0),
                Some(n) => node_peaks[n].clamp(0.0, 1.0),
            };

            let bg = if is_active {
                Color32::from_rgb(14, 34, 46)
            } else if resp.hovered() {
                Color32::from_rgb(13, 25, 36)
            } else {
                PANEL_DARK
            };
            let border = if is_active {
                col
            } else if resp.hovered() {
                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 130)
            } else {
                BORDER_SUBTLE
            };
            painter.rect_filled(rect, 4.0, bg);
            painter.rect_stroke(
                rect,
                4.0,
                Stroke::new(if is_active { 1.4 } else { 1.0 }, border),
                egui::StrokeKind::Inside,
            );

            let fg = if is_muted {
                Color32::from_rgb(90, 102, 114)
            } else if is_active {
                col
            } else {
                Color32::from_rgb(185, 206, 224)
            };
            painter.text(
                Pos2::new(rect.left() + 6.0, rect.top() + 9.0),
                egui::Align2::LEFT_CENTER,
                label,
                FontId::monospace(8.3),
                fg,
            );
            if is_muted {
                painter.text(
                    Pos2::new(rect.right() - 6.0, rect.top() + 9.0),
                    egui::Align2::RIGHT_CENTER,
                    "M",
                    FontId::monospace(7.8),
                    ALERT_RED,
                );
            } else if is_active {
                painter.text(
                    Pos2::new(rect.right() - 6.0, rect.top() + 9.0),
                    egui::Align2::RIGHT_CENTER,
                    "PRB",
                    FontId::monospace(7.0),
                    col,
                );
            }

            let meter = Rect::from_min_size(
                Pos2::new(rect.left() + 5.0, rect.bottom() - 8.5),
                Vec2::new((rect.width() - 10.0).max(8.0), 4.0),
            );
            painter.rect_filled(meter, 1.5, Color32::from_rgb(8, 14, 20));
            if !is_muted && level > 0.01 {
                let fill_col = if level > 0.90 { ALERT_RED } else { col };
                let fill = Rect::from_min_size(meter.min, Vec2::new(meter.width() * level, 4.0));
                painter.rect_filled(fill, 1.5, fill_col);
            }

            if resp
                .on_hover_text("Cliquer pour sonder ce bus sur l'oscilloscope & radar sonar")
                .clicked()
            {
                picked = Some(target);
            }
        }
    });

    picked
}

/// Dessine le compteur 16 pas live (`CTRL COUNTER`) synchronisé sur `step_16`.
pub fn draw_step_counter_16(
    ui: &mut egui::Ui,
    width: f32,
    current_step: u8,
    step_energy: &[f32; 16],
) {
    let desired = Vec2::new(width, 32.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 5.0, Color32::from_rgb(10, 15, 21));
    painter.rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let label_w = 96.0;
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        format!("CTRL {:02}/16", current_step + 1),
        FontId::monospace(10.5),
        NEON_CYAN,
    );

    let grid_left = rect.left() + label_w;
    let grid_w = (rect.width() - label_w - 8.0).max(32.0);
    let step_w = grid_w / 16.0;

    for (i, &energy) in step_energy.iter().enumerate() {
        let is_cur = i == current_step as usize;
        let is_beat = (i & 3) == 0;
        let e = energy.clamp(0.0, 1.0);
        let cell = Rect::from_min_size(
            Pos2::new(grid_left + i as f32 * step_w + 1.5, rect.top() + 5.0),
            Vec2::new((step_w - 3.0).max(4.0), rect.height() - 10.0),
        );
        let fill = if is_cur {
            NEON_MINT
        } else if e > 0.15 {
            Color32::from_rgba_unmultiplied(82, 185, 255, (50.0 + e * 155.0) as u8)
        } else if is_beat {
            Color32::from_rgb(24, 34, 46)
        } else {
            Color32::from_rgb(15, 21, 29)
        };
        painter.rect_filled(cell, 3.0, fill);
    }
}

/// Spectrogramme 3D bathymétrique façon scan de relief sous-marin :
/// jusqu'à 24 coupes spectrales en perspective avec occlusion convexe propre,
/// crêtes lumineuses Menthe/Cyan/Or et grille d'horizon abyssale.
pub fn draw_abyss_3d_terrain(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    history: &VecDeque<[f32; 32]>,
    beat_phase: f32,
) {
    let desired = Vec2::new(width.max(180.0), height.max(160.0));
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(4, 9, 14));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let pad_x = 18.0;
    let front_y = rect.bottom() - 20.0;
    let far_y = rect.top() + 34.0;
    let plot_w = (rect.width() - pad_x * 2.0).max(40.0);
    let plot_h = (front_y - far_y).max(60.0);
    let cx = rect.center().x;

    // Rayons de perspective fréquentielle (6 repères vers l'horizon)
    let far_w = plot_w * 0.56;
    for (idx, lbl) in [
        (1usize, "40Hz"),
        (7, "120Hz"),
        (13, "350Hz"),
        (19, "1k"),
        (25, "3k"),
        (30, "10k"),
    ] {
        let u = idx as f32 / 31.0;
        let x_front = cx - plot_w * 0.5 + u * plot_w;
        let x_far = cx - far_w * 0.5 + u * far_w;
        painter.line_segment(
            [Pos2::new(x_front, front_y), Pos2::new(x_far, far_y)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(45, 110, 138, 28)),
        );
        painter.text(
            Pos2::new(x_front, rect.bottom() - 8.5),
            egui::Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(7.5),
            Color32::from_rgb(90, 118, 140),
        );
    }

    // Repères de profondeur bathymétrique à gauche
    for (frac, lbl) in [
        (0.0f32, "-50m"),
        (0.33, "-150m"),
        (0.66, "-280m"),
        (1.0, "-400m"),
    ] {
        let y = front_y - frac.powf(0.82) * plot_h;
        let row_w = plot_w * (1.0 - frac * 0.44);
        let x0 = cx - row_w * 0.5;
        let x1 = cx + row_w * 0.5;
        painter.line_segment(
            [Pos2::new(x0, y), Pos2::new(x1, y)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(38, 88, 114, 24)),
        );
        if rect.width() >= 320.0 {
            painter.text(
                Pos2::new(rect.left() + 6.0, y),
                egui::Align2::LEFT_CENTER,
                lbl,
                FontId::monospace(6.8),
                Color32::from_rgb(66, 94, 116),
            );
        }
    }

    // Échantillonne jusqu'à 24 coupes spectrales (plus récente au premier plan)
    let slices: Vec<[f32; 32]> = history.iter().rev().step_by(2).take(24).copied().collect();
    let max_slices = slices.len().max(1);

    // Rendu de l'arrière vers l'avant (back-to-front) avec occlusion convexe par trapèzes
    for d in (0..slices.len()).rev() {
        let t = if max_slices > 1 {
            d as f32 / (max_slices - 1) as f32
        } else {
            0.0
        };
        let row_w = plot_w * (1.0 - t * 0.44);
        let base_y = front_y - t.powf(0.82) * plot_h;
        let amp_h = plot_h * 0.44 * (1.0 - t * 0.56);
        let left_x = cx - row_w * 0.5;
        let bins = &slices[d];

        let mut pts = Vec::with_capacity(32);
        let mut bases = Vec::with_capacity(32);
        for (i, &val) in bins.iter().enumerate() {
            let u = i as f32 / 31.0;
            let x = left_x + u * row_w;
            let v = val.clamp(0.0, 1.0);
            let ridge = (v * amp_h).max(0.0);
            pts.push(Pos2::new(x, base_y - ridge));
            bases.push(Pos2::new(x, base_y));
        }

        let occlude_fill = Color32::from_rgb(
            (4.0 + (1.0 - t) * 5.0) as u8,
            (9.0 + (1.0 - t) * 10.0) as u8,
            (14.0 + (1.0 - t) * 14.0) as u8,
        );
        for i in 0..31 {
            let p0 = pts[i];
            let p1 = pts[i + 1];
            let b0 = Pos2::new(bases[i].x, bases[i].y + 1.5);
            let b1 = Pos2::new(bases[i + 1].x, bases[i + 1].y + 1.5);
            painter.add(Shape::convex_polygon(
                vec![p0, p1, b1, b0],
                occlude_fill,
                Stroke::NONE,
            ));
        }

        let fade = (1.0 - t * 0.72).clamp(0.18, 1.0);
        let (ridge_col, halo_a, line_w) = if t < 0.25 {
            (
                Color32::from_rgba_unmultiplied(59, 245, 192, (235.0 * fade) as u8),
                (52.0 * fade) as u8,
                1.7,
            )
        } else if t < 0.62 {
            (
                Color32::from_rgba_unmultiplied(72, 198, 255, (205.0 * fade) as u8),
                (28.0 * fade) as u8,
                1.25,
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(40, 145, 175, (150.0 * fade) as u8),
                0,
                1.0,
            )
        };

        if halo_a > 4 {
            painter.add(Shape::line(
                pts.clone(),
                Stroke::new(
                    if t < 0.25 { 4.2 } else { 2.8 },
                    Color32::from_rgba_unmultiplied(
                        ridge_col.r(),
                        ridge_col.g(),
                        ridge_col.b(),
                        halo_a,
                    ),
                ),
            ));
        }
        painter.add(Shape::line(pts.clone(), Stroke::new(line_w, ridge_col)));

        // Crêtes dorées sur les pics d'énergie au premier plan
        if t < 0.30 {
            for i in 0..31 {
                if bins[i] > 0.62 || bins[i + 1] > 0.62 {
                    painter.line_segment(
                        [pts[i], pts[i + 1]],
                        Stroke::new(
                            2.0,
                            Color32::from_rgba_unmultiplied(245, 186, 68, (220.0 * fade) as u8),
                        ),
                    );
                }
            }
        }
    }

    let pulse = (1.0 - beat_phase.fract()).powf(2.0);
    let scan_col = Color32::from_rgba_unmultiplied(59, 245, 192, (120.0 + pulse * 135.0) as u8);
    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 11.0),
        egui::Align2::LEFT_CENTER,
        "BATHYMETRY // 3D SPECTRAL TERRAIN",
        FontId::monospace(9.5),
        NEON_MINT,
    );
    painter.text(
        Pos2::new(rect.right() - 10.0, rect.top() + 11.0),
        egui::Align2::RIGHT_CENTER,
        "SONAR DEPTH SCAN",
        FontId::monospace(8.4),
        scan_col,
    );
}

/// Paramètres du visualiseur circulaire `ORBITAL`.
pub struct OrbitalView<'a> {
    pub width: f32,
    pub height: f32,
    pub scope_buf: &'a VecDeque<f32>,
    pub bands: &'a [f32; 32],
    pub beat_phase: f32,
    pub playing: bool,
    pub peak: f32,
    pub rms: f32,
}

/// Mandala harmonique polaire : corolle FFT symétrique 64 points, 3 anneaux orbitaux
/// (`SUB / MID / AIR`) à satellites tournants et cœur audio 360° circulaire.
pub fn draw_orbital_mandala(ui: &mut egui::Ui, view: OrbitalView<'_>) {
    let OrbitalView {
        width,
        height,
        scope_buf,
        bands,
        beat_phase,
        playing,
        peak,
        rms,
    } = view;
    let desired = Vec2::new(width.max(180.0), height.max(160.0));
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(4, 9, 15));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let sub = (bands[..6].iter().sum::<f32>() / 6.0).clamp(0.0, 1.0);
    let mid = (bands[6..20].iter().sum::<f32>() / 14.0).clamp(0.0, 1.0);
    let air = (bands[20..].iter().sum::<f32>() / 12.0).clamp(0.0, 1.0);

    let center = rect.center();
    let max_r = (rect.height() * 0.44).min(rect.width() * 0.30).max(52.0);
    let phase = beat_phase.fract();
    let beat_pulse = if playing {
        (1.0 - phase).powf(2.2)
    } else {
        0.0
    };

    // Halo abyssal de fond + réticule fin
    painter.circle_stroke(
        center,
        max_r,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(45, 110, 138, 34)),
    );
    painter.circle_stroke(
        center,
        max_r * 0.68,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 245, 192, 24)),
    );
    for k in 0..12 {
        let a = (k as f32 / 12.0) * (2.0 * PI);
        painter.line_segment(
            [
                Pos2::new(
                    center.x + a.cos() * (max_r * 0.34),
                    center.y + a.sin() * (max_r * 0.34),
                ),
                Pos2::new(center.x + a.cos() * max_r, center.y + a.sin() * max_r),
            ],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(48, 92, 118, 22)),
        );
    }

    // 1. Corolle FFT symétrique 64 points (droite: 0..32, gauche: 31..0)
    let base_blossom_r = max_r * 0.56;
    let mut blossom_pts = Vec::with_capacity(64);
    let mut echo_pts = Vec::with_capacity(64);
    for idx in 0..64 {
        let band_idx = if idx < 32 { idx } else { 63 - idx };
        let v = bands[band_idx].clamp(0.0, 1.0);
        let a = -PI * 0.5 + (idx as f32 / 64.0) * (2.0 * PI);
        let r = base_blossom_r + v * (max_r * 0.44);
        let re = base_blossom_r * 0.78 + v * (max_r * 0.24);
        blossom_pts.push(Pos2::new(center.x + a.cos() * r, center.y + a.sin() * r));
        echo_pts.push(Pos2::new(center.x + a.cos() * re, center.y + a.sin() * re));
    }
    painter.add(Shape::closed_line(
        echo_pts,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(72, 198, 255, 85)),
    ));
    painter.add(Shape::closed_line(
        blossom_pts.clone(),
        Stroke::new(4.8, Color32::from_rgba_unmultiplied(59, 245, 192, 42)),
    ));
    painter.add(Shape::closed_line(blossom_pts, Stroke::new(1.5, NEON_CYAN)));

    // 2. 3 anneaux orbitaux énergétiques (SUB / MID / AIR) + satellites rotatifs
    let orbit_specs = [
        (max_r * (0.48 + sub * 0.08), NEON_MINT, sub, 1.0f32, 2usize),
        (max_r * (0.72 + mid * 0.08), NEON_CYAN, mid, -2.0f32, 3usize),
        (max_r * (0.94 + air * 0.07), AMBER_GOLD, air, 3.0f32, 3usize),
    ];
    for (r, col, energy, speed, count) in orbit_specs {
        let ring_a = (38.0 + energy * 145.0).clamp(28.0, 210.0) as u8;
        painter.circle_stroke(
            center,
            r,
            Stroke::new(
                1.0 + energy * 1.1,
                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), ring_a),
            ),
        );
        let spin = if playing {
            phase * speed * (2.0 * PI)
        } else {
            0.0
        };
        for s_i in 0..count {
            let a = spin + (s_i as f32 / count as f32) * (2.0 * PI);
            let p = Pos2::new(center.x + a.cos() * r, center.y + a.sin() * r);
            painter.circle_filled(
                p,
                4.2 + energy * 3.0,
                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 58),
            );
            painter.circle_filled(p, 2.2 + energy * 1.4, col);
        }
    }

    // 3. Cœur réacteur : forme d'onde audio bouclée à 360°
    let core_r = max_r * 0.34;
    let len = scope_buf.len();
    if len >= 180 {
        let start = len - 180;
        let mut core_pts = Vec::with_capacity(180);
        for k in 0..180 {
            let s = scope_buf[start + k].clamp(-1.0, 1.0);
            let a = (k as f32 / 180.0) * (2.0 * PI);
            let r = (core_r + s * core_r * 0.55).max(8.0);
            core_pts.push(Pos2::new(center.x + a.cos() * r, center.y + a.sin() * r));
        }
        painter.add(Shape::closed_line(
            core_pts.clone(),
            Stroke::new(4.2, Color32::from_rgba_unmultiplied(59, 245, 192, 52)),
        ));
        painter.add(Shape::closed_line(
            core_pts,
            Stroke::new(1.35, Color32::from_rgb(205, 255, 242)),
        ));
    }
    painter.circle_filled(
        center,
        6.0 + beat_pulse * 10.0,
        Color32::from_rgba_unmultiplied(59, 245, 192, (30.0 + beat_pulse * 80.0) as u8),
    );
    painter.circle_filled(center, 2.8, NEON_MINT);

    // HUD coins extérieurs
    let peak_db = if peak > 1e-6 {
        20.0 * peak.log10()
    } else {
        -96.0
    };
    let rms_db = if rms > 1e-6 {
        20.0 * rms.log10()
    } else {
        -96.0
    };
    let crest_db = (peak_db - rms_db).clamp(0.0, 48.0);

    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 11.0),
        egui::Align2::LEFT_CENTER,
        "ORBITAL // HARMONIC MANDALA",
        FontId::monospace(9.5),
        NEON_MINT,
    );
    painter.text(
        Pos2::new(rect.right() - 10.0, rect.top() + 11.0),
        egui::Align2::RIGHT_CENTER,
        format!("PK {peak_db:+.1}  RMS {rms_db:+.1}  CF +{crest_db:.1} dB"),
        FontId::monospace(8.5),
        TEXT_MUTED,
    );

    // Mini-jauges verticales SUB / MID / AIR en bas à gauche
    let g_base_y = rect.bottom() - 18.0;
    let g_h = 46.0f32.min((rect.height() - 60.0).max(24.0));
    for (idx, (lbl, val, col)) in [
        ("SUB", sub, NEON_MINT),
        ("MID", mid, NEON_CYAN),
        ("AIR", air, AMBER_GOLD),
    ]
    .iter()
    .enumerate()
    {
        let x = rect.left() + 14.0 + idx as f32 * 26.0;
        let track = Rect::from_min_size(Pos2::new(x, g_base_y - g_h), Vec2::new(10.0, g_h));
        painter.rect_filled(track, 2.0, Color32::from_rgb(13, 22, 32));
        let fh = g_h * (*val);
        if fh > 1.0 {
            let fill = Rect::from_min_size(Pos2::new(x, g_base_y - fh), Vec2::new(10.0, fh));
            painter.rect_filled(fill, 2.0, *col);
        }
        painter.text(
            Pos2::new(x + 5.0, rect.bottom() - 8.5),
            egui::Align2::CENTER_CENTER,
            *lbl,
            FontId::monospace(7.2),
            *col,
        );
    }

    painter.text(
        Pos2::new(rect.right() - 10.0, rect.bottom() - 10.0),
        egui::Align2::RIGHT_CENTER,
        format!("BEAT {:3.0}%", phase * 100.0),
        FontId::monospace(8.5),
        NEON_CYAN,
    );
}

/// Paramètres de la vue `RGB WAVE` (forme d'onde 3 bandes CDJ + timeline 5 stems + dynamique).
pub struct RgbWaveView<'a> {
    pub width: f32,
    pub height: f32,
    pub wave_ribbon: &'a VecDeque<(f32, f32, f32, f32)>,
    pub stem_history: &'a VecDeque<[f32; 5]>,
    pub bands: &'a [f32; 32],
    pub peak: f32,
    pub rms: f32,
}

/// Vue combinée Pioneer CDJ-3000 (forme d'onde RGB 3 bandes défilante) +
/// timeline d'énergie 5 bus (`SEQ / LEAD / CHRD / DRUM / FX`) + panneau dynamique mastering.
pub fn draw_rgb_waveform_and_stems(ui: &mut egui::Ui, view: RgbWaveView<'_>) {
    let RgbWaveView {
        width,
        height,
        wave_ribbon,
        stem_history,
        bands,
        peak,
        rms,
    } = view;
    let total_w = width.max(220.0);
    let total_h = height.max(220.0);
    let top_h = (total_h * 0.52).max(110.0);
    let bot_h = (total_h - top_h - 6.0).max(104.0);

    // ===== Panneau supérieur : CDJ 3-BAND RGB WAVEFORM =====
    let (top_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, top_h), Sense::hover());
    let tp = ui.painter_at(top_rect);
    tp.rect_filled(top_rect, 7.0, Color32::from_rgb(4, 9, 14));
    tp.rect_stroke(
        top_rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let pad_x = 10.0;
    let w_top = top_rect.top() + 22.0;
    let w_bot = top_rect.bottom() - 8.0;
    let w_mid = (w_top + w_bot) * 0.5;
    let w_half = ((w_bot - w_top) * 0.46).max(16.0);
    let plot_w = (top_rect.width() - pad_x * 2.0).max(20.0);

    tp.line_segment(
        [
            Pos2::new(top_rect.left() + pad_x, w_mid),
            Pos2::new(top_rect.right() - pad_x, w_mid),
        ],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(72, 198, 255, 38)),
    );

    let cols = 160usize;
    let col_w = plot_w / cols as f32;
    let start_col = cols.saturating_sub(wave_ribbon.len());
    for (i, &(amp, sub, mid, air)) in wave_ribbon.iter().rev().take(cols).enumerate() {
        let col_idx = cols - 1 - i;
        if col_idx < start_col && wave_ribbon.len() < cols {
            break;
        }
        let x = top_rect.left() + pad_x + col_idx as f32 * col_w;
        let a = amp.clamp(0.02, 1.0);
        let h = a * w_half;
        let e_sum = (sub + mid + air).max(0.001);
        let r = ((sub * 40.0 + mid * 72.0 + air * 245.0) / e_sum).clamp(20.0, 255.0) as u8;
        let g = ((sub * 235.0 + mid * 195.0 + air * 145.0) / e_sum).clamp(20.0, 255.0) as u8;
        let b = ((sub * 185.0 + mid * 255.0 + air * 96.0) / e_sum).clamp(20.0, 255.0) as u8;

        let outer = Rect::from_min_max(
            Pos2::new(x, w_mid - h),
            Pos2::new(x + (col_w - 0.5).max(1.0), w_mid + h),
        );
        tp.rect_filled(outer, 0.5, Color32::from_rgba_unmultiplied(r, g, b, 185));

        let core_h = h * 0.44;
        let inner = Rect::from_min_max(
            Pos2::new(x, w_mid - core_h),
            Pos2::new(x + (col_w - 0.5).max(1.0), w_mid + core_h),
        );
        let core_col = Color32::from_rgb(
            r.saturating_add(55),
            g.saturating_add(55),
            b.saturating_add(55),
        );
        tp.rect_filled(inner, 0.0, core_col);
    }

    // Playhead à droite
    let ph_x = top_rect.right() - pad_x;
    tp.line_segment(
        [Pos2::new(ph_x, w_top), Pos2::new(ph_x, w_bot)],
        Stroke::new(2.0, NEON_MINT),
    );

    tp.text(
        Pos2::new(top_rect.left() + 10.0, top_rect.top() + 11.0),
        egui::Align2::LEFT_CENTER,
        "CDJ // 3-BAND RGB WAVEFORM",
        FontId::monospace(9.5),
        NEON_CYAN,
    );
    let mut lx = top_rect.right() - 122.0;
    for (lbl, col) in [("SUB", NEON_MINT), ("MID", NEON_CYAN), ("AIR", AMBER_GOLD)] {
        tp.circle_filled(Pos2::new(lx, top_rect.top() + 11.0), 3.0, col);
        tp.text(
            Pos2::new(lx + 6.0, top_rect.top() + 11.0),
            egui::Align2::LEFT_CENTER,
            lbl,
            FontId::monospace(8.0),
            col,
        );
        lx += 39.0;
    }

    ui.add_space(6.0);

    // ===== Rangée inférieure : 5-BUS TIMELINE (72%) + MASTER DYNAMICS (28%) =====
    let left_panel_w = (total_w * 0.72 - 3.0).max(150.0);
    let right_panel_w = (total_w - left_panel_w - 6.0).max(100.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;

        // Timeline 5 stems
        let (st_rect, _) = ui.allocate_exact_size(Vec2::new(left_panel_w, bot_h), Sense::hover());
        let sp = ui.painter_at(st_rect);
        sp.rect_filled(st_rect, 7.0, Color32::from_rgb(5, 10, 15));
        sp.rect_stroke(
            st_rect,
            7.0,
            Stroke::new(1.0, BORDER_SUBTLE),
            egui::StrokeKind::Inside,
        );
        sp.text(
            Pos2::new(st_rect.left() + 10.0, st_rect.top() + 10.5),
            egui::Align2::LEFT_CENTER,
            "STEMS // 5-BUS TIMELINE",
            FontId::monospace(8.8),
            NEON_MINT,
        );

        const LANE_META: [(&str, Color32); 5] = [
            ("SEQ", NEON_CYAN),
            ("LEAD", NEON_MINT),
            ("CHRD", Color32::from_rgb(138, 156, 255)),
            ("DRUM", NEON_MAGENTA),
            ("FX", AMBER_GOLD),
        ];
        let lane_top = st_rect.top() + 20.0;
        let lane_h = ((st_rect.bottom() - 6.0 - lane_top) / 5.0).max(12.0);
        let trace_left = st_rect.left() + 42.0;
        let trace_w = (st_rect.right() - 8.0 - trace_left).max(40.0);
        let hist_cap = 96usize;
        let dx = trace_w / hist_cap as f32;

        for (lane_i, (lbl, col)) in LANE_META.iter().enumerate() {
            let y0 = lane_top + lane_i as f32 * lane_h;
            let y_base = y0 + lane_h - 3.0;
            sp.text(
                Pos2::new(st_rect.left() + 8.0, y0 + lane_h * 0.5),
                egui::Align2::LEFT_CENTER,
                *lbl,
                FontId::monospace(7.8),
                *col,
            );
            sp.line_segment(
                [
                    Pos2::new(trace_left, y_base),
                    Pos2::new(trace_left + trace_w, y_base),
                ],
                Stroke::new(1.0, Color32::from_rgb(16, 26, 36)),
            );

            let max_h = (lane_h - 5.0).max(4.0);
            for (k, frame) in stem_history.iter().rev().take(hist_cap).enumerate() {
                let v = frame[lane_i].clamp(0.0, 1.0);
                if v < 0.02 {
                    continue;
                }
                let x = trace_left + (hist_cap - 1 - k) as f32 * dx;
                let h = v * max_h;
                sp.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x, y_base - h),
                        Pos2::new(x + dx.max(1.2), y_base),
                    ),
                    0.0,
                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 195),
                );
            }
        }

        // Dynamique Master (SUB / MID / AIR + Crest Factor)
        let (dy_rect, _) = ui.allocate_exact_size(Vec2::new(right_panel_w, bot_h), Sense::hover());
        let dp = ui.painter_at(dy_rect);
        dp.rect_filled(dy_rect, 7.0, Color32::from_rgb(5, 10, 15));
        dp.rect_stroke(
            dy_rect,
            7.0,
            Stroke::new(1.0, BORDER_SUBTLE),
            egui::StrokeKind::Inside,
        );
        dp.text(
            Pos2::new(dy_rect.left() + 8.0, dy_rect.top() + 10.5),
            egui::Align2::LEFT_CENTER,
            "MASTER // DYN",
            FontId::monospace(8.5),
            AMBER_GOLD,
        );

        let sub = (bands[..6].iter().sum::<f32>() / 6.0).clamp(0.0, 1.0);
        let mid = (bands[6..20].iter().sum::<f32>() / 14.0).clamp(0.0, 1.0);
        let air = (bands[20..].iter().sum::<f32>() / 12.0).clamp(0.0, 1.0);
        let peak_db = if peak > 1e-6 {
            20.0 * peak.log10()
        } else {
            -96.0
        };
        let rms_db = if rms > 1e-6 {
            20.0 * rms.log10()
        } else {
            -96.0
        };
        let crest_db = (peak_db - rms_db).clamp(0.0, 24.0);

        let col_top = dy_rect.top() + 24.0;
        let col_bot = dy_rect.bottom() - 32.0;
        let col_h = (col_bot - col_top).max(24.0);
        let meter_w = ((dy_rect.width() - 28.0) / 3.0).clamp(12.0, 28.0);
        let start_mx = dy_rect.left() + (dy_rect.width() - (meter_w * 3.0 + 12.0)) * 0.5;
        for (i, (lbl, val, col)) in [
            ("S", sub, NEON_MINT),
            ("M", mid, NEON_CYAN),
            ("A", air, AMBER_GOLD),
        ]
        .iter()
        .enumerate()
        {
            let x = start_mx + i as f32 * (meter_w + 6.0);
            dp.rect_filled(
                Rect::from_min_size(Pos2::new(x, col_top), Vec2::new(meter_w, col_h)),
                2.0,
                Color32::from_rgb(13, 22, 32),
            );
            let fh = col_h * (*val);
            if fh > 1.0 {
                dp.rect_filled(
                    Rect::from_min_size(Pos2::new(x, col_bot - fh), Vec2::new(meter_w, fh)),
                    2.0,
                    *col,
                );
            }
            dp.text(
                Pos2::new(x + meter_w * 0.5, col_bot + 7.5),
                egui::Align2::CENTER_CENTER,
                *lbl,
                FontId::monospace(7.5),
                *col,
            );
        }

        // Barre Crest Factor avec zone club optimale (6..12 dB)
        let cf_rect = Rect::from_min_size(
            Pos2::new(dy_rect.left() + 8.0, dy_rect.bottom() - 16.0),
            Vec2::new((dy_rect.width() - 16.0).max(24.0), 6.0),
        );
        dp.rect_filled(cf_rect, 2.0, Color32::from_rgb(13, 22, 32));
        let zone_l = cf_rect.left() + cf_rect.width() * (6.0 / 24.0);
        let zone_w = cf_rect.width() * (6.0 / 24.0);
        dp.rect_filled(
            Rect::from_min_size(Pos2::new(zone_l, cf_rect.top()), Vec2::new(zone_w, 6.0)),
            1.0,
            Color32::from_rgba_unmultiplied(59, 245, 192, 48),
        );
        let cf_x = cf_rect.left() + cf_rect.width() * (crest_db / 24.0);
        dp.line_segment(
            [
                Pos2::new(cf_x, cf_rect.top() - 2.0),
                Pos2::new(cf_x, cf_rect.bottom() + 2.0),
            ],
            Stroke::new(2.0, AMBER_GOLD),
        );
        dp.text(
            Pos2::new(dy_rect.right() - 8.0, dy_rect.bottom() - 21.5),
            egui::Align2::RIGHT_CENTER,
            format!("CF +{crest_db:.1}dB"),
            FontId::monospace(7.2),
            TEXT_MUTED,
        );
    });
}

/// Paramètres du goniomètre stéréo `VECTOR`.
pub struct VectorView<'a> {
    pub width: f32,
    pub height: f32,
    pub scope_l: &'a VecDeque<f32>,
    pub scope_r: &'a VecDeque<f32>,
    pub peak: f32,
    pub rms: f32,
}

/// Goniomètre / Vectorscope stéréo vrai L/R (45° M/S) + corrélateur de phase Pearson,
/// largeur stéréo Mid/Side et double vu-mètre L/R + balance.
pub fn draw_stereo_vectorscope(ui: &mut egui::Ui, view: VectorView<'_>) {
    let VectorView {
        width,
        height,
        scope_l,
        scope_r,
        peak,
        rms,
    } = view;
    let total_w = width.max(240.0);
    let total_h = height.max(180.0);
    let gonio_w = (total_w * 0.60 - 3.0).max(160.0);
    let side_w = (total_w - gonio_w - 6.0).max(120.0);

    // Calcul des métriques stéréo sur les 256 derniers échantillons L/R
    let n = scope_l.len().min(scope_r.len()).min(256);
    let start_l = scope_l.len().saturating_sub(n);
    let start_r = scope_r.len().saturating_sub(n);
    let mut sum_lr = 0.0f32;
    let mut sum_l2 = 0.0f32;
    let mut sum_r2 = 0.0f32;
    let mut sum_m2 = 0.0f32;
    let mut sum_s2 = 0.0f32;
    let mut pk_l = 0.0f32;
    let mut pk_r = 0.0f32;
    for k in 0..n {
        let l = scope_l[start_l + k].clamp(-1.0, 1.0);
        let r = scope_r[start_r + k].clamp(-1.0, 1.0);
        let m = 0.5 * (l + r);
        let s = 0.5 * (l - r);
        sum_lr += l * r;
        sum_l2 += l * l;
        sum_r2 += r * r;
        sum_m2 += m * m;
        sum_s2 += s * s;
        pk_l = pk_l.max(l.abs());
        pk_r = pk_r.max(r.abs());
    }
    let nf = n.max(1) as f32;
    let rms_l = (sum_l2 / nf).sqrt();
    let rms_r = (sum_r2 / nf).sqrt();
    let rms_m = (sum_m2 / nf).sqrt();
    let rms_s = (sum_s2 / nf).sqrt();
    let corr = if sum_l2 > 1e-6 && sum_r2 > 1e-6 {
        (sum_lr / (sum_l2 * sum_r2).sqrt()).clamp(-1.0, 1.0)
    } else {
        1.0
    };
    let width_pct = ((rms_s / (rms_m + rms_s + 1e-6)) * 100.0).clamp(0.0, 100.0);
    let balance = ((rms_r - rms_l) / (rms_l + rms_r + 1e-6)).clamp(-1.0, 1.0);

    let to_db = |v: f32| if v > 1e-6 { 20.0 * v.log10() } else { -96.0 };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;

        // Goniomètre gauche
        let (gr, _) = ui.allocate_exact_size(Vec2::new(gonio_w, total_h), Sense::hover());
        let gp = ui.painter_at(gr);
        gp.rect_filled(gr, 7.0, Color32::from_rgb(4, 9, 14));
        gp.rect_stroke(
            gr,
            7.0,
            Stroke::new(1.0, BORDER_SUBTLE),
            egui::StrokeKind::Inside,
        );

        let c = Pos2::new(gr.center().x, gr.center().y + 6.0);
        let rad = (gr.width().min(gr.height() - 24.0) * 0.44).max(40.0);

        // Cercles et losange stéréo (M / S / L / R)
        for frac in [0.5f32, 1.0] {
            gp.circle_stroke(
                c,
                rad * frac,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(45, 110, 138, 32)),
            );
        }
        let m_top = Pos2::new(c.x, c.y - rad);
        let m_bot = Pos2::new(c.x, c.y + rad);
        let s_left = Pos2::new(c.x - rad, c.y);
        let s_right = Pos2::new(c.x + rad, c.y);
        gp.add(Shape::closed_line(
            vec![m_top, s_right, m_bot, s_left],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 245, 192, 34)),
        ));
        gp.line_segment(
            [m_top, m_bot],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(72, 198, 255, 28)),
        );
        gp.line_segment(
            [s_left, s_right],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(72, 198, 255, 28)),
        );
        let d = rad * 0.707;
        gp.line_segment(
            [Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 245, 192, 22)),
        );
        gp.line_segment(
            [Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 245, 192, 22)),
        );

        for (p, lbl) in [
            (Pos2::new(c.x - d - 7.0, c.y - d - 4.0), "L"),
            (Pos2::new(c.x + d + 7.0, c.y - d - 4.0), "R"),
            (Pos2::new(c.x, m_top.y - 7.0), "M"),
            (Pos2::new(s_right.x + 8.0, c.y), "S"),
        ] {
            gp.text(
                p,
                egui::Align2::CENTER_CENTER,
                lbl,
                FontId::monospace(8.0),
                TEXT_MUTED,
            );
        }

        // Trace Lissajous stéréo vraie L/R
        if n >= 2 {
            let scale = rad / peak.clamp(0.28, 1.0);
            let mut pts = Vec::with_capacity(n);
            for k in 0..n {
                let l = scope_l[start_l + k].clamp(-1.0, 1.0);
                let r = scope_r[start_r + k].clamp(-1.0, 1.0);
                let x = (l - r) * 0.707 * scale;
                let y = (l + r) * 0.707 * scale;
                pts.push(Pos2::new(
                    c.x + x.clamp(-rad, rad),
                    c.y - y.clamp(-rad, rad),
                ));
            }
            gp.add(Shape::line(
                pts.clone(),
                Stroke::new(3.6, Color32::from_rgba_unmultiplied(72, 198, 255, 42)),
            ));
            gp.add(Shape::line(
                pts,
                Stroke::new(1.25, Color32::from_rgba_unmultiplied(120, 255, 220, 220)),
            ));
        }

        gp.text(
            Pos2::new(gr.left() + 10.0, gr.top() + 11.0),
            egui::Align2::LEFT_CENTER,
            "VECTOR // STEREO GONIOMETER",
            FontId::monospace(9.2),
            NEON_MINT,
        );

        // Panneau Imager & Corrélation à droite
        let (ir, _) = ui.allocate_exact_size(Vec2::new(side_w, total_h), Sense::hover());
        let ip = ui.painter_at(ir);
        ip.rect_filled(ir, 7.0, Color32::from_rgb(5, 10, 15));
        ip.rect_stroke(
            ir,
            7.0,
            Stroke::new(1.0, BORDER_SUBTLE),
            egui::StrokeKind::Inside,
        );
        ip.text(
            Pos2::new(ir.left() + 10.0, ir.top() + 11.0),
            egui::Align2::LEFT_CENTER,
            "STEREO // IMAGER",
            FontId::monospace(9.0),
            NEON_CYAN,
        );

        let lx = ir.left() + 10.0;
        let inner_w = (ir.width() - 20.0).max(40.0);

        // 1. Barre de corrélation de phase (-1 .. 0 .. +1)
        let cy1 = ir.top() + 34.0;
        let corr_col = if corr < 0.0 {
            ALERT_RED
        } else if corr < 0.3 {
            AMBER_GOLD
        } else {
            NEON_MINT
        };
        ip.text(
            Pos2::new(lx, cy1 - 9.0),
            egui::Align2::LEFT_CENTER,
            "PHASE CORR",
            FontId::monospace(7.8),
            TEXT_MUTED,
        );
        ip.text(
            Pos2::new(ir.right() - 10.0, cy1 - 9.0),
            egui::Align2::RIGHT_CENTER,
            format!("{corr:+.2}"),
            FontId::monospace(8.5),
            corr_col,
        );
        let c_bar = Rect::from_min_size(Pos2::new(lx, cy1), Vec2::new(inner_w, 8.0));
        ip.rect_filled(
            Rect::from_min_size(c_bar.min, Vec2::new(inner_w * 0.5, 8.0)),
            1.0,
            Color32::from_rgba_unmultiplied(245, 78, 88, 52),
        );
        ip.rect_filled(
            Rect::from_min_size(
                Pos2::new(c_bar.left() + inner_w * 0.5, c_bar.top()),
                Vec2::new(inner_w * 0.15, 8.0),
            ),
            1.0,
            Color32::from_rgba_unmultiplied(245, 186, 68, 52),
        );
        ip.rect_filled(
            Rect::from_min_size(
                Pos2::new(c_bar.left() + inner_w * 0.65, c_bar.top()),
                Vec2::new(inner_w * 0.35, 8.0),
            ),
            1.0,
            Color32::from_rgba_unmultiplied(59, 245, 192, 56),
        );
        let c_x = c_bar.left() + inner_w * ((corr + 1.0) * 0.5);
        ip.line_segment(
            [
                Pos2::new(c_x, c_bar.top() - 2.0),
                Pos2::new(c_x, c_bar.bottom() + 2.0),
            ],
            Stroke::new(2.2, Color32::WHITE),
        );

        // 2. Largeur stéréo Mid / Side
        let cy2 = cy1 + 28.0;
        ip.text(
            Pos2::new(lx, cy2 - 9.0),
            egui::Align2::LEFT_CENTER,
            "STEREO WIDTH",
            FontId::monospace(7.8),
            TEXT_MUTED,
        );
        ip.text(
            Pos2::new(ir.right() - 10.0, cy2 - 9.0),
            egui::Align2::RIGHT_CENTER,
            format!("{width_pct:3.0}%"),
            FontId::monospace(8.5),
            NEON_CYAN,
        );
        let w_bar = Rect::from_min_size(Pos2::new(lx, cy2), Vec2::new(inner_w, 7.0));
        ip.rect_filled(w_bar, 2.0, Color32::from_rgb(14, 24, 34));
        if width_pct > 1.0 {
            ip.rect_filled(
                Rect::from_min_size(w_bar.min, Vec2::new(inner_w * (width_pct / 100.0), 7.0)),
                2.0,
                NEON_CYAN,
            );
        }
        ip.text(
            Pos2::new(lx, cy2 + 16.0),
            egui::Align2::LEFT_CENTER,
            format!("MID {:+.1}dB", to_db(rms_m)),
            FontId::monospace(7.6),
            NEON_MINT,
        );
        ip.text(
            Pos2::new(ir.right() - 10.0, cy2 + 16.0),
            egui::Align2::RIGHT_CENTER,
            format!("SIDE {:+.1}dB", to_db(rms_s)),
            FontId::monospace(7.6),
            AMBER_GOLD,
        );

        // 3. Double vu-mètre vertical L / R + balance
        let m_top = cy2 + 30.0;
        let m_bot = ir.bottom() - 34.0;
        let m_h = (m_bot - m_top).max(24.0);
        let mw = (inner_w * 0.28).clamp(18.0, 34.0);
        let gap = 14.0;
        let start_x = ir.center().x - (mw + gap * 0.5);
        for (idx, (lbl, pk, rv)) in [("L", pk_l, rms_l), ("R", pk_r, rms_r)].iter().enumerate() {
            let x = start_x + idx as f32 * (mw + gap);
            ip.rect_filled(
                Rect::from_min_size(Pos2::new(x, m_top), Vec2::new(mw, m_h)),
                2.0,
                Color32::from_rgb(13, 22, 32),
            );
            let rh = m_h * rv.clamp(0.0, 1.0);
            if rh > 1.0 {
                ip.rect_filled(
                    Rect::from_min_size(Pos2::new(x, m_bot - rh), Vec2::new(mw, rh)),
                    2.0,
                    NEON_MINT,
                );
            }
            let py = m_bot - m_h * pk.clamp(0.0, 1.0);
            ip.line_segment(
                [Pos2::new(x, py), Pos2::new(x + mw, py)],
                Stroke::new(2.0, if *pk > 0.90 { ALERT_RED } else { AMBER_GOLD }),
            );
            ip.text(
                Pos2::new(x + mw * 0.5, m_bot + 8.0),
                egui::Align2::CENTER_CENTER,
                *lbl,
                FontId::monospace(8.2),
                TEXT_MUTED,
            );
        }

        // Barre balance L/R
        let b_bar = Rect::from_min_size(Pos2::new(lx, ir.bottom() - 14.0), Vec2::new(inner_w, 5.0));
        ip.rect_filled(b_bar, 2.0, Color32::from_rgb(14, 24, 34));
        ip.line_segment(
            [
                Pos2::new(b_bar.center().x, b_bar.top() - 2.0),
                Pos2::new(b_bar.center().x, b_bar.bottom() + 2.0),
            ],
            Stroke::new(1.0, TEXT_MUTED),
        );
        let bx = b_bar.left() + inner_w * ((balance + 1.0) * 0.5);
        ip.circle_filled(Pos2::new(bx, b_bar.center().y), 3.4, NEON_CYAN);
        ip.text(
            Pos2::new(ir.right() - 10.0, ir.bottom() - 22.0),
            egui::Align2::RIGHT_CENTER,
            format!("RMS {:+.1}dB", to_db(rms)),
            FontId::monospace(7.2),
            TEXT_MUTED,
        );
    });
}

/// Paramètres du tunnel 3D réactif `PULSAR`.
pub struct PulsarView<'a> {
    pub width: f32,
    pub height: f32,
    pub scope_buf: &'a VecDeque<f32>,
    pub bands: &'a [f32; 32],
    pub beat_phase: f32,
    pub playing: bool,
    pub peak: f32,
}

/// Tunnel sonar 3D en perspective (`PULSAR`) : 14 anneaux concentriques zoomant au BPM,
/// déformés par le spectre FFT, rayons de vitesse haute fréquence et cœur audio live.
pub fn draw_pulsar_tunnel(ui: &mut egui::Ui, view: PulsarView<'_>) {
    let PulsarView {
        width,
        height,
        scope_buf,
        bands,
        beat_phase,
        playing,
        peak,
    } = view;
    let desired = Vec2::new(width.max(180.0), height.max(160.0));
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(4, 8, 14));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let sub = (bands[..6].iter().sum::<f32>() / 6.0).clamp(0.0, 1.0);
    let air = (bands[20..].iter().sum::<f32>() / 12.0).clamp(0.0, 1.0);
    let center = rect.center();
    let max_r = (rect.width().hypot(rect.height()) * 0.48).max(80.0);
    let phase = if playing { beat_phase.fract() } else { 0.0 };

    // 8 rails de perspective fuyant vers le centre
    for k in 0..8 {
        let a = (k as f32 / 8.0) * (2.0 * PI) + phase * 0.12;
        let end = Pos2::new(center.x + a.cos() * max_r, center.y + a.sin() * max_r);
        painter.line_segment(
            [center, end],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(40, 118, 146, 30)),
        );
    }

    // 14 anneaux 3D en perspective zoomant vers l'utilisateur au rythme du BPM
    const RINGS: usize = 14;
    const VERTS: usize = 20;
    for r_i in (0..RINGS).rev() {
        let z = ((r_i as f32 + (1.0 - phase)) / RINGS as f32).clamp(0.04, 1.0);
        let prox = 1.0 - z;
        let base_r = (max_r * (0.28 / (0.18 + z * 2.15))).min(max_r * 1.15);
        let twist = z * 0.85 + phase * 0.35;

        let mut pts = Vec::with_capacity(VERTS);
        for v in 0..VERTS {
            let u = v as f32 / VERTS as f32;
            let a = u * (2.0 * PI) + twist;
            let b_idx = ((v * 32) / VERTS) % 32;
            let deform =
                bands[b_idx].clamp(0.0, 1.0) * prox * (max_r * 0.14) + sub * prox * (max_r * 0.06);
            let rr = base_r + deform;
            pts.push(Pos2::new(center.x + a.cos() * rr, center.y + a.sin() * rr));
        }

        let col = if prox > 0.72 && peak > 0.65 {
            Color32::from_rgba_unmultiplied(245, 186, 68, (60.0 + prox * 175.0) as u8)
        } else if prox > 0.55 {
            Color32::from_rgba_unmultiplied(59, 245, 192, (45.0 + prox * 175.0) as u8)
        } else {
            Color32::from_rgba_unmultiplied(72, 198, 255, (28.0 + prox * 150.0) as u8)
        };
        if prox > 0.62 {
            painter.add(Shape::closed_line(
                pts.clone(),
                Stroke::new(
                    3.6,
                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 36),
                ),
            ));
        }
        painter.add(Shape::closed_line(pts, Stroke::new(1.0 + prox * 1.2, col)));
    }

    // Traînées de vitesse haute fréquence sur les passages aériens / hi-hats
    if air > 0.22 {
        let len_mul = (air - 0.20).clamp(0.0, 0.8);
        for s_i in 0..12 {
            let a = (s_i as f32 / 12.0) * (2.0 * PI) + phase * 1.7;
            let r0 = max_r * (0.20 + ((s_i as f32 * 0.37 + phase) % 0.45));
            let r1 = r0 + max_r * (0.12 + len_mul * 0.24);
            painter.line_segment(
                [
                    Pos2::new(center.x + a.cos() * r0, center.y + a.sin() * r0),
                    Pos2::new(center.x + a.cos() * r1, center.y + a.sin() * r1),
                ],
                Stroke::new(
                    1.5,
                    Color32::from_rgba_unmultiplied(245, 186, 68, (len_mul * 190.0) as u8),
                ),
            );
        }
    }

    // Petite forme d'onde live au cœur du point de fuite
    let len = scope_buf.len();
    if len >= 64 {
        let start = len - 64;
        let span_w = (rect.width() * 0.22).clamp(64.0, 130.0);
        let amp_h = (rect.height() * 0.10).clamp(14.0, 32.0);
        let mut w_pts = Vec::with_capacity(64);
        for k in 0..64 {
            let s = scope_buf[start + k].clamp(-1.0, 1.0);
            let x = center.x - span_w * 0.5 + (k as f32 / 63.0) * span_w;
            w_pts.push(Pos2::new(x, center.y - s * amp_h));
        }
        painter.add(Shape::line(
            w_pts.clone(),
            Stroke::new(3.2, Color32::from_rgba_unmultiplied(59, 245, 192, 55)),
        ));
        painter.add(Shape::line(
            w_pts,
            Stroke::new(1.3, Color32::from_rgb(220, 255, 245)),
        ));
    }

    let pulse = if playing {
        (1.0 - phase).powf(2.0)
    } else {
        0.2
    };
    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 11.0),
        egui::Align2::LEFT_CENTER,
        "PULSAR // SONAR WARP TUNNEL",
        FontId::monospace(9.5),
        NEON_MINT,
    );
    painter.text(
        Pos2::new(rect.right() - 10.0, rect.top() + 11.0),
        egui::Align2::RIGHT_CENTER,
        if playing { "WARP LOCK" } else { "STANDBY" },
        FontId::monospace(8.4),
        Color32::from_rgba_unmultiplied(59, 245, 192, (110.0 + pulse * 145.0) as u8),
    );
}

/// Live visual telemetry snapshot for the dedicated Niagara / Sillon Dual-Drone cockpit visualizer.
pub struct DroneVisState<'a> {
    pub width: f32,
    pub height: f32,
    pub enabled: bool,
    pub key_label: &'a str,
    pub interval_label: &'a str,
    pub level: f32,
    pub wave: f32,
    pub cutoff: f32,
    pub reso: f32,
    pub lfo_rate: f32,
    pub lfo_depth: f32,
    pub xmod: f32,
    pub swell_depth: f32,
    pub swell_beats: f32,
    pub morph_sec: f32,
    pub time_sec: f32,
    pub evolve_active: bool,
    pub wander_active: bool,
    pub active_gestures: [bool; 4],
}

/// Draws the animated SNLE Dual-Breath Drone oscilloscope & swell tide canvas.
pub fn draw_drone_visualizer(ui: &mut egui::Ui, view: DroneVisState<'_>) {
    let size = Vec2::new(view.width.max(220.0), view.height.clamp(86.0, 128.0));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(rect);

    let bg = Color32::from_rgb(7, 11, 16);
    painter.rect_filled(rect, 6.0, bg);
    let border_col = if view.enabled {
        Color32::from_rgba_unmultiplied(170, 140, 255, 115)
    } else {
        BORDER_SUBTLE
    };
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, border_col),
        egui::StrokeKind::Inside,
    );

    // Subtle sonar grid
    let grid_col = Color32::from_rgba_unmultiplied(70, 95, 125, 36);
    for i in 1..4 {
        let y = rect.top() + (i as f32 / 4.0) * rect.height();
        painter.line_segment(
            [
                Pos2::new(rect.left() + 2.0, y),
                Pos2::new(rect.right() - 2.0, y),
            ],
            Stroke::new(0.7, grid_col),
        );
    }
    for i in 1..8 {
        let x = rect.left() + (i as f32 / 8.0) * rect.width();
        painter.line_segment(
            [
                Pos2::new(x, rect.top() + 2.0),
                Pos2::new(x, rect.bottom() - 2.0),
            ],
            Stroke::new(0.7, grid_col),
        );
    }

    let mid_y = rect.center().y + 4.0;
    let usable_h = (rect.height() - 30.0).max(36.0);
    let amp = usable_h
        * 0.44
        * if view.enabled {
            0.35 + view.level.clamp(0.0, 1.0) * 0.65
        } else {
            0.14
        };
    let pts = 96usize;
    let x0 = rect.left() + 8.0;
    let span_w = (rect.width() - 16.0).max(100.0);

    let lfo_speed = 0.25 + view.lfo_rate.clamp(0.0, 1.0) * 2.8;
    let t = view.time_sec;

    // Swell tide translucent envelope (violet)
    let mut swell_pts = Vec::with_capacity(pts + 2);
    swell_pts.push(Pos2::new(x0, rect.bottom() - 4.0));
    for i in 0..=pts {
        let u = i as f32 / pts as f32;
        let x = x0 + u * span_w;
        let sw_freq = (4.0 / view.swell_beats.max(1.0)).clamp(0.18, 2.2);
        let sw = 0.5 + 0.5 * ((u * std::f32::consts::TAU * 1.5 - t * sw_freq).sin());
        let env = 0.25 + (1.0 - view.swell_depth * 0.55) * 0.40 + view.swell_depth * 0.55 * sw;
        let y = rect.bottom() - 4.0 - env * usable_h * 0.55 * if view.enabled { 1.0 } else { 0.3 };
        swell_pts.push(Pos2::new(x, y));
    }
    swell_pts.push(Pos2::new(x0 + span_w, rect.bottom() - 4.0));
    painter.add(Shape::convex_polygon(
        swell_pts.iter().copied().take(2).collect(),
        Color32::TRANSPARENT,
        Stroke::NONE,
    ));
    let swell_line: Vec<Pos2> = swell_pts[1..swell_pts.len() - 1].to_vec();
    let swell_col =
        Color32::from_rgba_unmultiplied(165, 130, 255, if view.enabled { 110 } else { 36 });
    painter.add(Shape::line(swell_line, Stroke::new(1.5, swell_col)));

    // Drone I (Amber Gold) & Drone II opposing breath (Neon Cyan)
    let mut d1_pts = Vec::with_capacity(pts + 1);
    let mut d2_pts = Vec::with_capacity(pts + 1);
    let harm = view.wave.clamp(0.0, 1.0);
    let cut_vis = 0.42 + view.cutoff.clamp(0.0, 1.0) * 0.58;
    let res_ripple = view.reso.clamp(0.0, 1.0) * 0.22;
    let xm = view.xmod.clamp(0.0, 1.0) * 0.32;

    for i in 0..=pts {
        let u = i as f32 / pts as f32;
        let x = x0 + u * span_w;
        let breath_1 = 0.55 + 0.45 * view.lfo_depth * (t * lfo_speed + u * 2.2).sin();
        let breath_2 = 0.55 - 0.45 * view.lfo_depth * (t * lfo_speed * 0.64 + u * 2.2).sin();

        let p1 = u * std::f32::consts::TAU * 2.0 + t * 1.4;
        let s1 = p1.sin() + harm * 0.45 * (2.0 * p1).sin() + res_ripple * (4.0 * p1).sin();
        let y1 = mid_y - s1 * amp * cut_vis * breath_1 * 0.65;

        let p2 = u * std::f32::consts::TAU * 3.0 - t * 1.05 + s1 * xm * 2.5;
        let s2 = p2.sin() + harm * 0.40 * (2.0 * p2).sin() + res_ripple * (3.0 * p2).sin();
        let y2 = mid_y - s2 * amp * cut_vis * breath_2 * 0.65;

        d1_pts.push(Pos2::new(x, y1));
        d2_pts.push(Pos2::new(x, y2));
    }

    let a_main = if view.enabled { 235 } else { 70 };
    let a_glow = if view.enabled { 52 } else { 18 };
    let col_d1 = Color32::from_rgba_unmultiplied(245, 190, 72, a_main);
    let col_d2 = Color32::from_rgba_unmultiplied(72, 224, 255, a_main);
    painter.add(Shape::line(
        d1_pts.clone(),
        Stroke::new(3.8, Color32::from_rgba_unmultiplied(245, 190, 72, a_glow)),
    ));
    painter.add(Shape::line(d1_pts, Stroke::new(1.5, col_d1)));
    painter.add(Shape::line(
        d2_pts.clone(),
        Stroke::new(3.8, Color32::from_rgba_unmultiplied(72, 224, 255, a_glow)),
    ));
    painter.add(Shape::line(d2_pts, Stroke::new(1.5, col_d2)));

    // Header labels (strict ASCII/Latin-1)
    let hdr = format!(
        "DUAL-DRONE // {} {} · MORPH {:.2}s",
        view.key_label, view.interval_label, view.morph_sec
    );
    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 11.0),
        egui::Align2::LEFT_CENTER,
        hdr,
        FontId::monospace(9.2),
        if view.enabled {
            Color32::from_rgb(190, 165, 255)
        } else {
            TEXT_MUTED
        },
    );

    let status = if !view.enabled {
        "BYPASSED".to_string()
    } else if view.evolve_active && view.wander_active {
        "EVOLVE + WANDER".to_string()
    } else if view.evolve_active {
        "AUTO-EVOLVE".to_string()
    } else if view.wander_active {
        "WANDER".to_string()
    } else {
        "MANUAL".to_string()
    };
    painter.text(
        Pos2::new(rect.right() - 10.0, rect.top() + 11.0),
        egui::Align2::RIGHT_CENTER,
        status,
        FontId::monospace(8.5),
        if view.enabled && (view.evolve_active || view.wander_active) {
            NEON_MINT
        } else {
            TEXT_MUTED
        },
    );

    // Legend & active gesture chips along bottom edge
    painter.text(
        Pos2::new(rect.left() + 10.0, rect.bottom() - 9.0),
        egui::Align2::LEFT_CENTER,
        "I: AMBER  II: CYAN  SWELL: VIOLET",
        FontId::monospace(7.8),
        TEXT_MUTED,
    );
    const GNAMES: [&str; 4] = ["WEIGHT", "WASH", "SNARL", "SHIM"];
    let mut gx = rect.right() - 10.0;
    for idx in (0..4).rev() {
        if view.active_gestures[idx] {
            let lbl = GNAMES[idx];
            painter.text(
                Pos2::new(gx, rect.bottom() - 9.0),
                egui::Align2::RIGHT_CENTER,
                lbl,
                FontId::monospace(8.0),
                AMBER_GOLD,
            );
            gx -= 48.0;
        }
    }
}

/// Configuration for the reusable submarine-phosphor 2D XY controller pad.
pub struct XyPadSpec<'a> {
    pub width: f32,
    pub height: f32,
    pub top_left: &'a str,
    pub bottom_right: &'a str,
    pub x_tag: &'a str,
    pub y_tag: &'a str,
    pub accent: Color32,
    pub y_accent: Color32,
    pub default_xy: (f32, f32),
    pub drift_active: bool,
    pub live_xy: Option<(f32, f32)>,
    pub time_sec: f32,
    pub center_cross: bool,
}

/// Interactive 2D phosphor XY pad with grid, live readout, ghost modulation dot & double-click reset.
pub fn draw_phosphor_xy_pad(
    ui: &mut egui::Ui,
    spec: &XyPadSpec<'_>,
    x: &mut f32,
    y: &mut f32,
) -> bool {
    let size = Vec2::new(spec.width.max(180.0), spec.height.max(112.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let mut changed = false;

    if resp.double_clicked() {
        *x = spec.default_xy.0.clamp(0.0, 1.0);
        *y = spec.default_xy.1.clamp(0.0, 1.0);
        changed = true;
    } else if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let nx = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let ny = (1.0 - (pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        if (nx - *x).abs() > 0.0015 || (ny - *y).abs() > 0.0015 {
            *x = nx;
            *y = ny;
            changed = true;
        }
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, Color32::from_rgb(7, 12, 17));
    let active_border = spec.drift_active || resp.dragged();
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(
            if resp.dragged() { 1.3 } else { 1.0 },
            if active_border {
                Color32::from_rgba_unmultiplied(
                    spec.accent.r(),
                    spec.accent.g(),
                    spec.accent.b(),
                    145,
                )
            } else {
                BORDER_SUBTLE
            },
        ),
        egui::StrokeKind::Inside,
    );

    let grid_col = Color32::from_rgba_unmultiplied(80, 110, 135, 36);
    for i in 1..4 {
        let gx = rect.left() + (i as f32 / 4.0) * rect.width();
        let gy = rect.top() + (i as f32 / 4.0) * rect.height();
        let is_mid = i == 2 && spec.center_cross;
        let stroke = if is_mid {
            Stroke::new(0.95, Color32::from_rgba_unmultiplied(110, 165, 195, 78))
        } else {
            Stroke::new(0.7, grid_col)
        };
        painter.line_segment(
            [
                Pos2::new(gx, rect.top() + 2.0),
                Pos2::new(gx, rect.bottom() - 2.0),
            ],
            stroke,
        );
        painter.line_segment(
            [
                Pos2::new(rect.left() + 2.0, gy),
                Pos2::new(rect.right() - 2.0, gy),
            ],
            stroke,
        );
    }

    let cx = rect.left() + x.clamp(0.0, 1.0) * rect.width();
    let cy = rect.top() + (1.0 - y.clamp(0.0, 1.0)) * rect.height();
    let pt = Pos2::new(cx, cy);

    // Crosshairs in accent tint
    let cross_col =
        Color32::from_rgba_unmultiplied(spec.accent.r(), spec.accent.g(), spec.accent.b(), 72);
    painter.line_segment(
        [Pos2::new(rect.left(), cy), Pos2::new(rect.right(), cy)],
        Stroke::new(0.85, cross_col),
    );
    painter.line_segment(
        [Pos2::new(cx, rect.top()), Pos2::new(cx, rect.bottom())],
        Stroke::new(0.85, cross_col),
    );

    // Ghost autonomous modulation target dot + tether line
    if let Some((lx, ly)) = spec.live_xy {
        let gpx = rect.left() + lx.clamp(0.0, 1.0) * rect.width();
        let gpy = rect.top() + (1.0 - ly.clamp(0.0, 1.0)) * rect.height();
        let gpt = Pos2::new(gpx, gpy);
        painter.line_segment(
            [pt, gpt],
            Stroke::new(0.9, Color32::from_rgba_unmultiplied(59, 245, 192, 65)),
        );
        painter.circle_filled(gpt, 6.5, Color32::from_rgba_unmultiplied(59, 245, 192, 40));
        painter.circle_filled(gpt, 3.0, NEON_MINT);
    }

    // Organic breathing halo
    if spec.drift_active {
        let pulse = 0.5 + 0.5 * (spec.time_sec * 2.2).sin();
        let r = 14.0 + pulse * 14.0;
        painter.circle_stroke(
            pt,
            r,
            Stroke::new(
                1.4,
                Color32::from_rgba_unmultiplied(59, 245, 192, (125.0 - pulse * 62.0) as u8),
            ),
        );
    }
    painter.circle_filled(
        pt,
        12.5,
        Color32::from_rgba_unmultiplied(spec.accent.r(), spec.accent.g(), spec.accent.b(), 36),
    );
    painter.circle_filled(
        pt,
        8.5,
        Color32::from_rgba_unmultiplied(spec.accent.r(), spec.accent.g(), spec.accent.b(), 68),
    );
    painter.circle_filled(pt, 4.8, spec.accent);
    painter.circle_stroke(pt, 4.8, Stroke::new(1.0, Color32::WHITE));

    painter.text(
        Pos2::new(rect.left() + 7.0, rect.top() + 9.0),
        egui::Align2::LEFT_CENTER,
        spec.top_left,
        FontId::monospace(8.5),
        spec.y_accent,
    );
    painter.text(
        Pos2::new(rect.right() - 7.0, rect.bottom() - 9.0),
        egui::Align2::RIGHT_CENTER,
        spec.bottom_right,
        FontId::monospace(8.5),
        spec.accent,
    );
    let readout = format!(
        "{} {:>3}%  {} {:>3}%",
        spec.x_tag,
        (*x * 100.0).round() as i32,
        spec.y_tag,
        (*y * 100.0).round() as i32
    );
    painter.text(
        Pos2::new(rect.right() - 7.0, rect.top() + 9.0),
        egui::Align2::RIGHT_CENTER,
        readout,
        FontId::monospace(8.0),
        TEXT_MUTED,
    );
    painter.text(
        Pos2::new(rect.left() + 7.0, rect.bottom() - 9.0),
        egui::Align2::LEFT_CENTER,
        "DBL-CLICK RESET",
        FontId::monospace(7.4),
        Color32::from_rgba_unmultiplied(130, 155, 175, 115),
    );

    changed
}
