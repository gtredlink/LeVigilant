//! Widgets vectoriels custom GPU (`egui::Painter` sur backend `wgpu`) pour LeVigilant :
//! - Thème obsidienne / néon haute densité.
//! - Encodeur rotatif vectoriel à arc lumineux (`draw_rotary_encoder`).
//! - Oscilloscope à halo phosphore + badge limiteur (`draw_phosphor_scope`).
//! - Matrice de gates 4 pistes (`draw_gate_matrix`).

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

/// Dessine un encodeur rotatif vectoriel (drag vertical, molette, double-clic = reset).
/// Retourne `true` si la valeur a changé.
pub fn draw_rotary_encoder(
    ui: &mut egui::Ui,
    slot_num: usize,
    label: &str,
    value: &mut f32,
    default_value: f32,
    accent: Color32,
) -> bool {
    let mut changed = false;
    let size = Vec2::new(98.0, 92.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());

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
    let bg = if response.dragged() || response.hovered() {
        Color32::from_rgb(19, 28, 38)
    } else {
        PANEL_DARK
    };
    let border = if response.dragged() {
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
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );

    // En-tête slot (ex. E1  CUTOFF)
    painter.text(
        Pos2::new(rect.left() + 7.0, rect.top() + 11.0),
        egui::Align2::LEFT_CENTER,
        format!("E{slot_num}"),
        FontId::monospace(9.5),
        TEXT_MUTED,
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
        let glow = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 55);
        painter.add(Shape::line(active_pts.clone(), Stroke::new(6.5, glow)));
        painter.add(Shape::line(active_pts, Stroke::new(3.0, accent)));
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
    painter.line_segment([p_in, p_out], Stroke::new(2.0, accent));

    // Valeur numérique en bas
    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 10.0),
        egui::Align2::CENTER_CENTER,
        format!("{:3.0}%", v * 100.0),
        FontId::monospace(10.5),
        Color32::from_rgb(215, 228, 240),
    );

    changed
}

/// Métriques affichées en incrustation HUD dans l'oscilloscope.
pub struct ScopeView<'a> {
    pub width: f32,
    pub scope_buf: &'a VecDeque<f32>,
    pub scope_window: usize,
    pub probe_label: &'a str,
    pub peak: f32,
    pub rms: f32,
    pub limiter_active: bool,
}

/// Dessine l'oscilloscope temps réel avec halo phosphore et HUD PEAK/RMS/LIM.
pub fn draw_phosphor_scope(ui: &mut egui::Ui, view: ScopeView<'_>) {
    let ScopeView {
        width,
        scope_buf,
        scope_window,
        probe_label,
        peak,
        rms,
        limiter_active,
    } = view;
    let desired = Vec2::new(width, 138.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(7, 11, 15));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    // Graticule discret + réticule Sonar concentrique SNLE
    let grid_col = Color32::from_rgb(19, 28, 37);
    let sonar_col = Color32::from_rgba_unmultiplied(59, 245, 192, 18);
    let sc = rect.center();
    for r in [24.0f32, 46.0, 66.0] {
        painter.circle_stroke(sc, r, Stroke::new(1.0, sonar_col));
    }
    for i in 1..4 {
        let y = rect.top() + rect.height() * (i as f32 / 4.0);
        painter.line_segment(
            [
                Pos2::new(rect.left() + 2.0, y),
                Pos2::new(rect.right() - 2.0, y),
            ],
            Stroke::new(1.0, grid_col),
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
        let half_h = rect.height() * 0.42;
        let mut points = Vec::with_capacity(scope_window);
        for i in 0..scope_window {
            let s = scope_buf[start_idx + i].clamp(-1.0, 1.0);
            let x = rect.left() + (i as f32 / (scope_window - 1) as f32) * rect.width();
            let y = center_y - s * half_h;
            points.push(Pos2::new(x, y));
        }

        // Double passe : halo phosphore doux + trace centrale nette
        let bloom = Color32::from_rgba_unmultiplied(59, 245, 192, 42);
        painter.add(Shape::line(points.clone(), Stroke::new(5.5, bloom)));
        painter.add(Shape::line(points, Stroke::new(1.7, NEON_MINT)));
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

    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 12.0),
        egui::Align2::LEFT_CENTER,
        format!("SCOPE // {probe_label}"),
        FontId::monospace(10.5),
        NEON_CYAN,
    );
    painter.text(
        Pos2::new(rect.right() - 62.0, rect.top() + 12.0),
        egui::Align2::RIGHT_CENTER,
        format!("PK {peak_db:+.1} dB  RMS {rms_db:+.1} dB"),
        FontId::monospace(10.0),
        TEXT_MUTED,
    );

    // Badge Limiteur Sécurité (-1 dBFS)
    let lim_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 52.0, rect.top() + 5.0),
        Vec2::new(44.0, 14.0),
    );
    let (lim_bg, lim_fg) = if limiter_active {
        (
            Color32::from_rgba_unmultiplied(245, 190, 75, 65),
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
        FontId::monospace(9.5),
        lim_fg,
    );
}

/// Anneau Sonar Euclidien circulaire (façon JIANT FM + console SNLE) :
/// affiche `steps` pas en cercle, relie les `hits` actifs en polygone géométrique et suit la tête de lecture.
pub fn draw_euclid_ring(
    ui: &mut egui::Ui,
    title: &str,
    steps: u8,
    mask: u16,
    cur_step: usize,
    accent: Color32,
) {
    let size = 104.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = size * 0.38;
    let n = (steps.clamp(2, 16)) as usize;

    painter.rect_filled(rect, 4.0, Color32::from_rgb(7, 12, 17));
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, Color32::from_rgb(28, 52, 66)),
        egui::StrokeKind::Inside,
    );
    // Réticule sonar concentrique
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(1.0, Color32::from_rgb(24, 46, 58)),
    );
    painter.circle_stroke(
        center,
        radius * 0.55,
        Stroke::new(0.8, Color32::from_rgb(16, 30, 38)),
    );

    let mut active_pts: Vec<Pos2> = Vec::with_capacity(n);
    let step_pos = |i: usize| -> Pos2 {
        let ang = -std::f32::consts::FRAC_PI_2 + (i as f32 / n as f32) * std::f32::consts::TAU;
        Pos2::new(center.x + ang.cos() * radius, center.y + ang.sin() * radius)
    };

    for i in 0..n {
        if (mask & (1u16 << i)) != 0 {
            active_pts.push(step_pos(i));
        }
    }

    // Polygone euclidien reliant les impulsions actives
    if active_pts.len() >= 2 {
        let poly_col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 155);
        for k in 0..active_pts.len() {
            let a = active_pts[k];
            let b = active_pts[(k + 1) % active_pts.len()];
            painter.line_segment([a, b], Stroke::new(1.3, poly_col));
        }
    }

    // Points des pas + tête de lecture active
    let ph = cur_step % n;
    for i in 0..n {
        let p = step_pos(i);
        let active = (mask & (1u16 << i)) != 0;
        let is_ph = i == ph;
        if is_ph {
            painter.line_segment(
                [center, p],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 90)),
            );
        }
        let r = if is_ph {
            4.2
        } else if active {
            3.2
        } else {
            1.8
        };
        let col = if is_ph && active {
            Color32::WHITE
        } else if is_ph {
            AMBER_GOLD
        } else if active {
            accent
        } else {
            Color32::from_rgb(46, 66, 80)
        };
        painter.circle_filled(p, r, col);
    }

    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        title,
        FontId::monospace(8.5),
        accent,
    );
}

/// Dessine la matrice de gates / CV 4 pistes défilante (style analyseur logique).
pub fn draw_gate_matrix(ui: &mut egui::Ui, width: f32, gate_history: &VecDeque<[f32; 4]>) {
    let desired = Vec2::new(width, 138.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(7, 11, 15));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let lane_labels = ["GATE", "PTCH", "ACC", "XOR"];
    let lane_colors = [NEON_MINT, NEON_CYAN, AMBER_GOLD, NEON_MAGENTA];

    let label_w = 46.0;
    let plot_left = rect.left() + label_w;
    let plot_w = (rect.width() - label_w - 8.0).max(10.0);
    let lane_h = rect.height() / 4.0;
    let cols = gate_history.len().max(1);
    let cell_w = plot_w / cols as f32;

    for (lane, (&name, &base_col)) in lane_labels.iter().zip(lane_colors.iter()).enumerate() {
        let y0 = rect.top() + lane as f32 * lane_h;
        if lane > 0 {
            painter.line_segment(
                [
                    Pos2::new(rect.left() + 4.0, y0),
                    Pos2::new(rect.right() - 4.0, y0),
                ],
                Stroke::new(1.0, Color32::from_rgb(18, 26, 35)),
            );
        }

        painter.text(
            Pos2::new(rect.left() + 8.0, y0 + lane_h * 0.5),
            egui::Align2::LEFT_CENTER,
            name,
            FontId::monospace(10.0),
            base_col,
        );

        for (col, frame) in gate_history.iter().enumerate() {
            let v = frame[lane].clamp(0.0, 1.0);
            if v > 0.03 {
                let bar_h = (lane_h - 8.0) * v;
                let x = plot_left + col as f32 * cell_w;
                let cell = Rect::from_min_size(
                    Pos2::new(x, y0 + lane_h - 4.0 - bar_h),
                    Vec2::new((cell_w - 1.0).max(1.4), bar_h),
                );
                let alpha = (65.0 + v * 190.0) as u8;
                let col_rgba = Color32::from_rgba_unmultiplied(
                    base_col.r(),
                    base_col.g(),
                    base_col.b(),
                    alpha,
                );
                painter.rect_filled(cell, 1.5, col_rgba);
            }
        }
    }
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
pub fn draw_spectrum_32(ui: &mut egui::Ui, width: f32, bands: &[f32; 32], peaks: &[f32; 32]) {
    let desired = Vec2::new(width, 138.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(7, 11, 15));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let pad_x = 8.0;
    let pad_top = 20.0;
    let pad_bot = 8.0;
    let plot_w = (rect.width() - pad_x * 2.0).max(16.0);
    let plot_h = (rect.height() - pad_top - pad_bot).max(16.0);
    let bar_step = plot_w / 32.0;
    let bar_w = (bar_step - 2.0).max(2.0);

    for (i, (&band, &peak)) in bands.iter().zip(peaks.iter()).enumerate() {
        let v = band.clamp(0.0, 1.0);
        let p = peak.clamp(0.0, 1.0);
        let x = rect.left() + pad_x + i as f32 * bar_step;
        let h = v * plot_h;
        let col = if i < 10 {
            NEON_MINT
        } else if i < 22 {
            NEON_CYAN
        } else {
            AMBER_GOLD
        };

        if h > 1.0 {
            let bar_rect = Rect::from_min_size(
                Pos2::new(x, rect.bottom() - pad_bot - h),
                Vec2::new(bar_w, h),
            );
            let fill = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 195);
            painter.rect_filled(bar_rect, 1.5, fill);
        }

        let py = rect.bottom() - pad_bot - p * plot_h;
        painter.line_segment(
            [Pos2::new(x, py), Pos2::new(x + bar_w, py)],
            Stroke::new(1.6, Color32::from_rgb(235, 245, 255)),
        );
    }

    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 10.0),
        egui::Align2::LEFT_CENTER,
        "SPECTRUM // 32-BAND LOG",
        FontId::monospace(10.0),
        NEON_CYAN,
    );
}

/// Dessine la courbe glissante Loudness / RMS (dBFS).
pub fn draw_loudness_curve(ui: &mut egui::Ui, width: f32, lufs_history: &VecDeque<f32>) {
    let desired = Vec2::new(width, 138.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 7.0, Color32::from_rgb(7, 11, 15));
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let ref_y = rect.top() + rect.height() * 0.32;
    painter.line_segment(
        [
            Pos2::new(rect.left() + 6.0, ref_y),
            Pos2::new(rect.right() - 6.0, ref_y),
        ],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 190, 75, 70)),
    );

    let len = lufs_history.len();
    if len >= 2 {
        let mut pts = Vec::with_capacity(len);
        for (i, &db) in lufs_history.iter().enumerate() {
            let norm = ((db + 54.0) / 54.0).clamp(0.0, 1.0);
            let x = rect.left() + 6.0 + (i as f32 / (len - 1) as f32) * (rect.width() - 12.0);
            let y = rect.bottom() - 8.0 - norm * (rect.height() - 28.0);
            pts.push(Pos2::new(x, y));
        }
        let glow = Color32::from_rgba_unmultiplied(245, 190, 75, 45);
        painter.add(Shape::line(pts.clone(), Stroke::new(4.5, glow)));
        painter.add(Shape::line(pts, Stroke::new(1.6, AMBER_GOLD)));
    }

    let cur_db = lufs_history.back().copied().unwrap_or(-60.0);
    painter.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 10.0),
        egui::Align2::LEFT_CENTER,
        "LOUDNESS // RMS",
        FontId::monospace(10.0),
        AMBER_GOLD,
    );
    painter.text(
        Pos2::new(rect.right() - 10.0, rect.top() + 10.0),
        egui::Align2::RIGHT_CENTER,
        format!("{cur_db:+.1} dB"),
        FontId::monospace(10.0),
        Color32::from_rgb(220, 232, 242),
    );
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
