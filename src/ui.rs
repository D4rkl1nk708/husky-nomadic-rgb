//! egui front-end: one window, no browser, no local server.

use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke, Vec2};

use crate::device::{Cmd, DeviceHandle, Snapshot};
use crate::protocol::{
    effect_name, hue_ramp, normalize_speed, Rgb, ZoneInfo, ZoneState, EFFECT_NAMES,
};
use crate::store::ScheduleRule;

const BG: Color32 = Color32::from_rgb(10, 12, 15);
const PANEL: Color32 = Color32::from_rgb(17, 21, 27);
const PANEL_SOFT: Color32 = Color32::from_rgb(13, 17, 22);
const LINE: Color32 = Color32::from_rgb(30, 36, 44);
const TEXT: Color32 = Color32::from_rgb(231, 237, 243);
const MUTED: Color32 = Color32::from_rgb(126, 136, 148);
const OK: Color32 = Color32::from_rgb(61, 220, 132);
const ERR: Color32 = Color32::from_rgb(255, 107, 97);
const WARN: Color32 = Color32::from_rgb(214, 170, 90);

pub struct App {
    device: DeviceHandle,
    snapshot: Snapshot,
    selected_zone: u8,
    draft: ZoneState,
    draft_zone: u8,
    dirty: bool,
    last_send: Instant,
    new_profile: String,
    new_rule_name: String,
    new_rule_start: String,
    new_rule_end: String,
    new_rule_profile: String,
    animation_start: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.all_styles_mut(|style| {
            style.visuals = visuals();
            style.spacing.item_spacing = Vec2::new(8.0, 8.0);
            style.spacing.button_padding = Vec2::new(10.0, 6.0);
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(13.0));
            style
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(13.0));
            style
                .text_styles
                .insert(egui::TextStyle::Small, egui::FontId::proportional(11.0));
        });

        let device = DeviceHandle::spawn();
        let snapshot = device.snapshot();
        let selected_zone = snapshot.zones.first().map(|z| z.id).unwrap_or(1);
        let draft = snapshot.state(selected_zone).cloned().unwrap_or_default();

        Self {
            device,
            snapshot,
            selected_zone,
            draft,
            draft_zone: selected_zone,
            dirty: false,
            last_send: Instant::now() - Duration::from_secs(5),
            new_profile: String::new(),
            new_rule_name: String::new(),
            new_rule_start: "08:00".into(),
            new_rule_end: "18:00".into(),
            new_rule_profile: String::new(),
            animation_start: Instant::now(),
        }
    }

    fn zone(&self) -> Option<&ZoneInfo> {
        self.snapshot.zone(self.selected_zone)
    }

    fn select_zone(&mut self, zone: u8) {
        self.selected_zone = zone;
        self.draft = self.snapshot.state(zone).cloned().unwrap_or_default();
        self.draft_zone = zone;
        self.dirty = false;
    }

    /// Marks the draft as changed and schedules a debounced write.
    fn touch(&mut self) {
        self.dirty = true;
    }

    fn flush(&mut self) {
        if !self.dirty || self.draft_zone != self.selected_zone {
            return;
        }
        if self.last_send.elapsed() < Duration::from_millis(120) {
            return;
        }
        self.device.send(Cmd::WriteZone {
            zone: self.selected_zone,
            state: self.draft.normalized(),
        });
        self.last_send = Instant::now();
        self.dirty = false;
    }
}

fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = PANEL_SOFT;
    v.faint_bg_color = Color32::from_rgb(20, 25, 31);
    v.override_text_color = Some(TEXT);
    v.widgets.noninteractive.bg_fill = PANEL_SOFT;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive.bg_fill = Color32::from_rgb(21, 26, 33);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(201, 210, 219));
    v.widgets.hovered.bg_fill = Color32::from_rgb(28, 35, 44);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(58, 69, 82));
    v.widgets.active.bg_fill = Color32::from_rgb(33, 41, 52);
    v.widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(72, 85, 100));
    v.selection.bg_fill = Color32::from_rgb(40, 58, 78);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    let _ = &v;
    v
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.snapshot = self.device.snapshot();
        if self.draft_zone != self.selected_zone {
            self.select_zone(self.selected_zone);
        }
        // keep the controls in sync with what the keyboard kept, unless the user is mid-edit
        if !self.dirty {
            if let Some(state) = self.snapshot.state(self.selected_zone) {
                if *state != self.draft && self.last_send.elapsed() > Duration::from_millis(400) {
                    self.draft = state.clone();
                }
            }
        }
        if self.new_rule_profile.is_empty() {
            self.new_rule_profile = self.snapshot.active_profile.clone();
        }

        self.flush();

        let accent = self
            .draft
            .colors
            .first()
            .copied()
            .map(color32)
            .unwrap_or(Color32::from_rgb(255, 59, 48));

        top_bar(self, root, accent);
        if self.snapshot.blind {
            egui::Panel::top("aviso-wireless")
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(40, 32, 14))
                        .inner_margin(egui::Margin::symmetric(16, 7)),
                )
                .show(root, |ui| {
                    ui.label(
                        RichText::new(
                            "⚠  ligado pelo wireless: este link não aceita configuração de RGB — os comandos não são confirmados. Plugue o cabo USB para aplicar.",
                        )
                        .size(11.5)
                        .color(WARN),
                    );
                });
        }
        // as faixas inferiores entram ANTES dos paineis laterais para ocuparem a
        // largura toda da janela (depois deles, so sobra a coluna central)
        if self.zone().is_some() {
            egui::Panel::bottom("effects")
                .resizable(false)
                .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin {
                    left: 14,
                    right: 14,
                    top: 10,
                    bottom: 6,
                }))
                .show(root, |ui| self.effects_panel(ui, accent));
        }
        egui::Panel::bottom("schedule")
            .resizable(false)
            .frame(panel_frame())
            .show(root, |ui| self.schedule_panel(ui, accent));
        egui::Panel::left("zones")
            .exact_size(236.0)
            .resizable(false)
            .frame(panel_frame())
            .show(root, |ui| self.left_column(ui, accent));
        egui::Panel::right("controls")
            .exact_size(324.0)
            .resizable(false)
            .frame(panel_frame())
            .show(root, |ui| self.right_column(ui, accent));
        egui::CentralPanel::default()
            .frame(panel_frame())
            .show(root, |ui| self.center(ui, accent));

        // animation + debounce timers
        root.ctx().request_repaint_after(Duration::from_millis(33));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.device.send(Cmd::Shutdown);
    }
}

fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG)
        .inner_margin(egui::Margin::same(14))
}

fn color32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(10.5)
            .color(Color32::from_rgb(174, 184, 194)),
    );
}

fn top_bar(app: &mut App, root: &mut egui::Ui, accent: Color32) {
    egui::Panel::top("top")
        .frame(
            egui::Frame::new()
                .fill(PANEL_SOFT)
                .inner_margin(egui::Margin::symmetric(16, 11))
                .stroke(Stroke::new(1.0, LINE)),
        )
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("▣").size(18.0).color(accent));
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("HUSKY NOMADIC")
                            .size(13.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.label(
                        RichText::new("controle de iluminação · 260D:0101")
                            .size(10.5)
                            .color(MUTED),
                    );
                });

                ui.add_space(18.0);

                let (dot, label) = if app.snapshot.connected {
                    (
                        OK,
                        format!("conectado · PID 0x{:04X}", app.snapshot.pid.unwrap_or(0)),
                    )
                } else {
                    (Color32::from_rgb(224, 72, 63), "desconectado".to_string())
                };
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.0, dot);
                    ui.label(
                        RichText::new(label)
                            .size(12.0)
                            .color(Color32::from_rgb(196, 204, 213)),
                    );
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut chosen = app.snapshot.active_profile.clone();
                    egui::ComboBox::from_id_salt("profile")
                        .selected_text(RichText::new(&chosen).size(12.0))
                        .width(160.0)
                        .show_ui(ui, |ui| {
                            for name in &app.snapshot.profiles {
                                ui.selectable_value(&mut chosen, name.clone(), name);
                            }
                        });
                    if chosen != app.snapshot.active_profile {
                        app.device.send(Cmd::SetActiveProfile(chosen));
                    }
                    ui.label(RichText::new("perfil").size(10.5).color(MUTED));
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Aplicar perfil")
                                    .size(12.0)
                                    .strong()
                                    .color(BG),
                            )
                            .fill(accent)
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        app.device
                            .send(Cmd::ApplyProfile(app.snapshot.active_profile.clone()));
                    }
                });
            });

            if let Some(error) = &app.snapshot.error {
                ui.add_space(4.0);
                let color = if app.snapshot.blind {
                    Color32::from_rgb(214, 170, 90)
                } else {
                    ERR
                };
                ui.label(RichText::new(error).size(11.0).color(color));
            }
        });
}

impl App {
    fn left_column(&mut self, ui: &mut egui::Ui, accent: Color32) {
        section_title(ui, "Zonas");
        ui.add_space(8.0);

        let zones = self.snapshot.zones.clone();
        if zones.is_empty() {
            ui.label(
                RichText::new("nenhuma zona lida — verifique o cabo")
                    .size(11.5)
                    .color(MUTED),
            );
        }
        for zone in &zones {
            let state = self.snapshot.state(zone.id);
            let selected = zone.id == self.selected_zone;
            let frame = egui::Frame::new()
                .fill(if selected {
                    Color32::from_rgb(20, 26, 34)
                } else {
                    PANEL_SOFT
                })
                .stroke(Stroke::new(1.0, if selected { accent } else { LINE }))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(egui::Margin::same(9));
            let response = frame
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(zone.label()).size(12.5).strong().color(TEXT));
                    let effect = state
                        .map(|s| effect_name(s.effect))
                        .unwrap_or_else(|| "—".into());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}×{} · {} efx",
                                zone.rows,
                                zone.cols,
                                zone.effects.len()
                            ))
                            .size(10.0)
                            .color(MUTED),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(effect).size(10.0).color(MUTED));
                        });
                    });
                    let colors: Vec<Rgb> = state.map(|s| s.colors.clone()).unwrap_or_default();
                    ui.add_space(3.0);
                    let (rect, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
                    if colors.is_empty() {
                        striped_bar(ui, rect);
                    } else {
                        let width = rect.width() / colors.len() as f32;
                        for (index, color) in colors.iter().enumerate() {
                            let cell = egui::Rect::from_min_size(
                                rect.min + Vec2::new(index as f32 * width, 0.0),
                                Vec2::new(width - 1.0, rect.height()),
                            );
                            ui.painter()
                                .rect_filled(cell, CornerRadius::same(2), color32(*color));
                        }
                    }
                })
                .response;
            if response.interact(Sense::click()).clicked() {
                self.select_zone(zone.id);
            }
            ui.add_space(6.0);
        }

        ui.add_space(8.0);
        section_title(ui, "Perfis");
        ui.add_space(6.0);
        let profiles = self.snapshot.profiles.clone();
        let active = self.snapshot.active_profile.clone();
        for name in profiles {
            ui.horizontal(|ui| {
                let is_active = name == active;
                let label = RichText::new(&name).size(12.0).color(if is_active {
                    TEXT
                } else {
                    Color32::from_rgb(190, 200, 210)
                });
                if ui.selectable_label(is_active, label).clicked() {
                    self.device.send(Cmd::SetActiveProfile(name.clone()));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("×").size(12.0).color(MUTED))
                                .frame(false),
                        )
                        .on_hover_text("excluir perfil")
                        .clicked()
                    {
                        self.device.send(Cmd::DeleteProfile(name.clone()));
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("▸").size(12.0).color(MUTED))
                                .frame(false),
                        )
                        .on_hover_text("aplicar perfil")
                        .clicked()
                    {
                        self.device.send(Cmd::ApplyProfile(name.clone()));
                    }
                });
            });
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_profile)
                    .hint_text("novo perfil")
                    .desired_width(140.0),
            );
            if ui.button("Salvar").clicked() {
                let name = self.new_profile.trim().to_string();
                if !name.is_empty() {
                    self.device.send(Cmd::SaveProfile { name });
                    self.new_profile.clear();
                }
            }
        });

        ui.add_space(12.0);
        let mut apply_on_connect = self.snapshot.apply_on_connect;
        if ui
            .checkbox(
                &mut apply_on_connect,
                RichText::new("Reaplicar perfil ao conectar").size(11.5),
            )
            .changed()
        {
            self.device.send(Cmd::SetApplyOnConnect(apply_on_connect));
        }
        ui.label(
            RichText::new("O estado fica gravado no teclado: sem o app aberto a cor continua.")
                .size(10.5)
                .color(MUTED),
        );
    }

    fn center(&mut self, ui: &mut egui::Ui, accent: Color32) {
        if self.snapshot.zones.is_empty() {
            empty_state(
                ui,
                "Nenhuma zona lida",
                if self.snapshot.connected {
                    "O teclado respondeu pelo receptor 2.4 GHz, que só repete o que já está gravado.
                     Conecte o cabo USB para configurar a iluminação."
                } else {
                    "Conecte o teclado pelo cabo USB para o app ler e gravar a iluminação."
                },
                accent,
            );
            return;
        }
        ui.horizontal(|ui| {
            section_title(ui, "Prévia ao vivo");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let meta = self
                    .snapshot
                    .zone(1)
                    .map(|z| format!("{0}×{1} · {2} leds", z.rows, z.cols, z.leds()))
                    .unwrap_or_default();
                ui.label(RichText::new(meta).size(10.5).color(MUTED));
            });
        });
        ui.add_space(8.0);

        let (rows, cols) = self
            .snapshot
            .zones
            .iter()
            .find(|z| z.rows * z.cols >= 40)
            .map(|z| (z.rows as f32, z.cols as f32))
            .unwrap_or((6.0, 15.0));
        let width = ui.available_width() - 8.0;
        let gap = 5.0;
        let cell_w = (width - 20.0 - gap * (cols - 1.0)) / cols;
        let cell_h = cell_w * 0.86;
        let preview_height = (cell_h * rows + gap * (rows - 1.0) + 28.0)
            .min(ui.available_height() - 150.0)
            .max(140.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, preview_height), Sense::hover());
        let time = self.animation_start.elapsed().as_secs_f32();
        draw_matrix(
            ui,
            rect,
            &self.snapshot,
            self.selected_zone,
            &self.draft,
            time,
        );

        ui.add_space(10.0);
        section_title(ui, "Barra lateral · 16 leds");
        let (strip_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
        draw_strip(ui, strip_rect, &self.snapshot, time);

        ui.add_space(10.0);
        egui::Frame::new()
            .fill(PANEL_SOFT)
            .stroke(Stroke::new(1.0, LINE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("ATALHOS DO PRÓPRIO TECLADO")
                        .size(9.5)
                        .color(Color32::from_rgb(174, 184, 194)),
                );
                ui.label(
                    RichText::new(
                        "fn + \\ troca efeito   ·   fn + ] troca cor   ·   fn + ←/→ velocidade   ·   fn + espaço brilho",
                    )
                    .size(10.5)
                    .color(MUTED),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "perfis e regras: {}   ·   teclado 260D:0101 (Dareu TK51G / EK75)",
                        self.snapshot.data_dir
                    ))
                    .size(10.0)
                    .color(MUTED),
                );
            });
        let _ = accent;
    }

    fn right_column(&mut self, ui: &mut egui::Ui, accent: Color32) {
        let zone = self.zone().cloned();
        if zone.is_none() {
            section_title(ui, "Controles");
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Os efeitos ficam disponíveis quando o teclado é lido pelo cabo USB.",
                )
                .size(11.5)
                .color(MUTED),
            );
            let _ = accent;
            return;
        }
        ui.horizontal(|ui| {
            let title = zone
                .as_ref()
                .map(|z| z.label())
                .unwrap_or_else(|| "Zona".to_string());
            section_title(ui, &title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(RichText::new("Desligar").size(11.5)).frame(true))
                    .clicked()
                {
                    self.draft = ZoneState {
                        effect: 0,
                        brightness: 0,
                        ..self.draft.clone()
                    };
                    self.touch();
                    self.last_send = Instant::now() - Duration::from_secs(1);
                }
            });
        });
        ui.add_space(8.0);

        #[cfg(debug_assertions)]
        if std::env::var("NOMADIC_UI_DEBUG").is_ok() {
            eprintln!(
                "[ui] painel direito: avail={:.1} max_rect={:?}",
                ui.available_width(),
                ui.max_rect()
            );
        }
        // mede a largura FORA da area de rolagem: dentro dela o available_width
        // fica maior que o painel (por causa da barra), e os itens alinhados a
        // direita vazavam para fora da janela
        let content_width = (ui.available_width() - 12.0).max(120.0);
        egui::ScrollArea::vertical()
            .id_salt("zone-controls")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(content_width);

                let ignores = zone
                    .as_ref()
                    .map(|z| z.ignores_colors_for(self.draft.effect))
                    .unwrap_or(false);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("COR").size(10.5).color(MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if self.draft.colors.is_empty() {
                            "RGB".to_string()
                        } else {
                            format!("#{}", self.draft.colors[0].hex())
                        };
                        ui.label(RichText::new(label).size(11.0).monospace().color(MUTED));
                    });
                });

                let mut rgb = self
                    .draft
                    .colors
                    .first()
                    .copied()
                    .unwrap_or(Rgb::new(255, 255, 255))
                    .to_f32();
                ui.horizontal(|ui| {
                    if ui.color_edit_button_rgb(&mut rgb).changed() {
                        let color = Rgb::from_f32(rgb);
                        if self.draft.colors.is_empty() {
                            self.draft.colors.push(color);
                        } else {
                            self.draft.colors[0] = color;
                        }
                        self.touch();
                    }
                    if ui
                        .button("+ cor")
                        .on_hover_text("até 5 cores por zona")
                        .clicked()
                        && self.draft.colors.len() < 5
                    {
                        let color = Rgb::from_f32(rgb);
                        self.draft.colors.push(color);
                        self.touch();
                    }
                    if ui.button("limpar").clicked() {
                        self.draft.colors.clear();
                        self.touch();
                    }
                });

                let mut remove: Option<usize> = None;
                ui.horizontal(|ui| {
                    for (index, color) in self.draft.colors.iter().enumerate() {
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(5), color32(*color));
                        if response.clicked() {
                            remove = Some(index);
                        }
                        if response.hovered() {
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "×",
                                egui::FontId::proportional(12.0),
                                Color32::BLACK,
                            );
                        }
                    }
                });
                if let Some(index) = remove {
                    self.draft.colors.remove(index);
                    self.touch();
                }

                if ignores {
                    ui.label(
                        RichText::new(if self.draft.effect == 3 {
                            "este efeito usa as cores do firmware"
                        } else if self.selected_zone == 4 && self.draft.effect == 1 {
                            "a barra lateral usa um padrão fixo de 16 cores neste efeito"
                        } else {
                            "este efeito não usa cor"
                        })
                        .size(10.5)
                        .color(Color32::from_rgb(214, 170, 90)),
                    );
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("BRILHO").size(10.5).color(MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}", self.draft.brightness))
                                .size(11.0)
                                .monospace()
                                .color(MUTED),
                        );
                    });
                });
                if ui
                    .add(egui::Slider::new(&mut self.draft.brightness, 0..=255).show_value(false))
                    .changed()
                {
                    self.touch();
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("VELOCIDADE").size(10.5).color(MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if crate::protocol::has_speed(self.draft.effect) {
                            format!("{}", normalize_speed(self.draft.effect, self.draft.speed))
                        } else {
                            "—".to_string()
                        };
                        ui.label(RichText::new(label).size(11.0).monospace().color(MUTED));
                    });
                });
                let seg_w =
                    ((ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0).max(56.0);
                ui.horizontal(|ui| {
                    for (value, label) in [(1u8, "lenta"), (2, "normal"), (3, "rápida")] {
                        let selected = normalize_speed(self.draft.effect, self.draft.speed)
                            == value
                            && crate::protocol::has_speed(self.draft.effect);
                        let button =
                            egui::Button::new(RichText::new(label).size(11.5).color(if selected {
                                Color32::BLACK
                            } else {
                                TEXT
                            }))
                            .fill(if selected { accent } else { PANEL_SOFT })
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(seg_w, 28.0));
                        if ui.add(button).clicked() {
                            self.draft.speed = value;
                            self.touch();
                        }
                    }
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("DIREÇÃO").size(10.5).color(MUTED));
                });
                let flag_w = ((ui.available_width() - ui.spacing().item_spacing.x) / 2.0).max(48.0);
                ui.horizontal(|ui| {
                    for (value, label) in [(0u8, "→"), (1, "←")] {
                        let selected = self.draft.flag == value;
                        let button =
                            egui::Button::new(RichText::new(label).size(12.0).color(if selected {
                                Color32::BLACK
                            } else {
                                TEXT
                            }))
                            .fill(if selected { accent } else { PANEL_SOFT })
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(flag_w, 28.0));
                        if ui.add(button).clicked() {
                            self.draft.flag = value;
                            self.touch();
                        }
                    }
                });
                ui.label(
                    RichText::new(
                        "gravada na firmware, mas nesta versão a Onda não muda de sentido",
                    )
                    .size(10.0)
                    .color(MUTED),
                );

                ui.add_space(10.0);
                if let Some(message) = &self.snapshot.message {
                    if message.age.elapsed() < Duration::from_secs(6) {
                        ui.label(
                            RichText::new(&message.text)
                                .size(11.0)
                                .color(if message.warn {
                                    WARN
                                } else if message.ok {
                                    OK
                                } else {
                                    ERR
                                }),
                        );
                    }
                }
            });
    }

    /// Faixa inferior com todos os efeitos da zona selecionada.
    fn effects_panel(&mut self, ui: &mut egui::Ui, accent: Color32) {
        let Some(zone) = self.zone().cloned() else {
            return;
        };
        let mut effects: Vec<u8> = zone.effects.clone();
        if effects.is_empty() {
            effects = EFFECT_NAMES.iter().map(|(id, _)| *id).collect();
        }

        section_title(ui, "Efeitos da zona");
        ui.add_space(6.0);

        let columns = 9.0; // 18 efeitos = duas fileiras, cabe sem rolagem
        let spacing = ui.spacing().item_spacing.x;
        // -3 de folga: sem isso o nono botao nao cabe e a fileira quebra em tres
        let cell_w =
            (((ui.available_width() - spacing * (columns - 1.0)) / columns) - 3.0).max(88.0);

        let grid_width = ui.available_width() - 12.0;
        egui::ScrollArea::vertical()
            .id_salt("effects-grid")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_width(grid_width);
                ui.horizontal_wrapped(|ui| {
                    for id in effects {
                        let selected = self.draft.effect == id;
                        let text = RichText::new(format!("{:02} {}", id, effect_name(id)))
                            .size(10.5)
                            .color(if selected { Color32::BLACK } else { TEXT });
                        let button = egui::Button::new(text)
                            .fill(if selected { accent } else { PANEL_SOFT })
                            .stroke(Stroke::new(1.0, if selected { accent } else { LINE }))
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(cell_w, 24.0))
                            .truncate();
                        if ui.add(button).on_hover_text(effect_name(id)).clicked() {
                            self.draft.effect = id;
                            self.touch();
                        }
                    }
                });
            });
    }

    fn schedule_panel(&mut self, ui: &mut egui::Ui, accent: Color32) {
        section_title(ui, "Modo automático");
        ui.add_space(4.0);

        let rules = self.snapshot.schedule.clone();
        let profiles = self.snapshot.profiles.clone();
        let mut changed = false;
        let mut updated = rules.clone();

        egui::ScrollArea::vertical()
            .id_salt("rules")
            .max_height(64.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (index, rule) in rules.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let mut days = rule.days.clone();
                        ui.label(RichText::new(&rule.name).size(11.5).color(TEXT));
                        ui.add_space(6.0);
                        for (day, label) in ["D", "S", "T", "Q", "Q", "S", "S"].iter().enumerate() {
                            let on = days.contains(&(day as u8));
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(*label).size(10.0).color(if on {
                                            TEXT
                                        } else {
                                            MUTED
                                        }),
                                    )
                                    .fill(if on {
                                        Color32::from_rgb(28, 37, 48)
                                    } else {
                                        PANEL_SOFT
                                    })
                                    .corner_radius(CornerRadius::same(4))
                                    .min_size(Vec2::splat(20.0)),
                                )
                                .clicked()
                            {
                                if on {
                                    days.retain(|d| *d != day as u8);
                                } else {
                                    days.push(day as u8);
                                    days.sort_unstable();
                                }
                                updated[index].days = days.clone();
                                changed = true;
                            }
                        }
                        ui.label(
                            RichText::new(format!("{} → {}", rule.start, rule.end))
                                .size(10.5)
                                .monospace()
                                .color(MUTED),
                        );
                        ui.label(RichText::new(&rule.profile).size(11.0).color(TEXT));
                        if ui
                            .add(
                                egui::Button::new(RichText::new("×").size(11.0).color(MUTED))
                                    .frame(false),
                            )
                            .clicked()
                        {
                            updated.remove(index);
                            changed = true;
                        }
                    });
                }
            });

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_rule_name)
                    .hint_text("nome da regra")
                    .desired_width(150.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.new_rule_start)
                    .desired_width(56.0)
                    .hint_text("08:00"),
            );
            ui.label(RichText::new("→").size(11.0).color(MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_rule_end)
                    .desired_width(56.0)
                    .hint_text("18:00"),
            );
            egui::ComboBox::from_id_salt("rule-profile")
                .selected_text(self.new_rule_profile.clone())
                .width(130.0)
                .show_ui(ui, |ui| {
                    for name in &profiles {
                        ui.selectable_value(&mut self.new_rule_profile, name.clone(), name);
                    }
                });
            if ui
                .add(
                    egui::Button::new(RichText::new("Adicionar regra").size(11.5).color(BG))
                        .fill(accent)
                        .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                let name = if self.new_rule_name.trim().is_empty() {
                    "Regra".to_string()
                } else {
                    self.new_rule_name.trim().to_string()
                };
                updated.push(ScheduleRule {
                    name,
                    enabled: true,
                    days: vec![1, 2, 3, 4, 5],
                    start: self.new_rule_start.clone(),
                    end: self.new_rule_end.clone(),
                    profile: self.new_rule_profile.clone(),
                });
                changed = true;
                self.new_rule_name.clear();
            }
        });

        if changed {
            self.device.send(Cmd::SetSchedule(updated));
        }
    }
}

/// Cartão central para quando não há nada para mostrar.
fn empty_state(ui: &mut egui::Ui, title: &str, detail: &str, accent: Color32) {
    let height = ui.available_height().max(200.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(8, 10, 13));
    let center = rect.center() - Vec2::new(0.0, 20.0);
    painter.circle_stroke(center, 26.0, Stroke::new(1.5, LINE));
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        "⌨",
        egui::FontId::proportional(22.0),
        accent,
    );
    painter.text(
        center + Vec2::new(0.0, 46.0),
        egui::Align2::CENTER_CENTER,
        title,
        egui::FontId::proportional(14.0),
        TEXT,
    );
    let detail_rect = egui::Rect::from_center_size(
        center + Vec2::new(0.0, 86.0),
        Vec2::new((rect.width() - 80.0).max(200.0), 60.0),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(detail_rect));
    child.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    child.label(RichText::new(detail).size(11.5).color(MUTED));
}

fn striped_bar(ui: &egui::Ui, rect: egui::Rect) {
    let steps = 6;
    let width = rect.width() / steps as f32;
    let colors = [
        Color32::from_rgb(255, 0, 0),
        Color32::from_rgb(255, 220, 0),
        Color32::from_rgb(0, 220, 90),
        Color32::from_rgb(0, 210, 255),
        Color32::from_rgb(40, 90, 255),
        Color32::from_rgb(210, 60, 255),
    ];
    for (index, color) in colors.iter().enumerate() {
        let cell = egui::Rect::from_min_size(
            rect.min + Vec2::new(index as f32 * width, 0.0),
            Vec2::new(width, rect.height()),
        );
        ui.painter()
            .rect_filled(cell, CornerRadius::same(2), *color);
    }
}

/// Colour of one LED for the chosen effect, mirroring the firmware animations.
fn led_color(state: &ZoneState, x: usize, y: usize, cols: usize, time: f32) -> Rgb {
    let base = state.colors.first().copied();
    let fx = x as f32;
    let fy = y as f32;
    let wave = |phase: f32| 0.22 + 0.78 * (phase.sin() * 0.5 + 0.5);
    match state.effect {
        0 => Rgb::new(8, 10, 14),
        1 => base.unwrap_or(Rgb::new(255, 255, 255)),
        2 => {
            let k = 0.35 + 0.65 * (time * 2.1).sin().abs();
            scale(base.unwrap_or(Rgb::new(255, 255, 255)), k)
        }
        3 => hue_ramp(time * 0.25 + (fx + fy) * 0.02),
        5 => match base {
            Some(color) => scale(
                color,
                0.12 + 0.88
                    * ((fx / cols as f32 * std::f32::consts::TAU - time * 2.4).sin() * 0.5 + 0.5)
                        .powi(2),
            ),
            None => hue_ramp(fx * 0.066 - time * 0.33),
        },
        20 => hue_ramp(fx * 0.066 + fy * 0.03 - time * 0.3),
        21 => scale(
            base.unwrap_or(Rgb::new(200, 220, 255)),
            wave(fx / cols as f32 * std::f32::consts::TAU - time * 2.4),
        ),
        26 => scale(
            base.unwrap_or(Rgb::new(120, 200, 255)),
            0.15 + 0.85 * (fy * 1.1 - time * 2.0).sin().max(0.0),
        ),
        27 => {
            let head = (time * 6.0) as usize % cols.max(1);
            let k = if x == head { 1.0 } else { 0.14 };
            scale(base.unwrap_or(Rgb::new(0, 200, 255)), k)
        }
        28 => scale(
            base.unwrap_or(Rgb::new(255, 0, 60)),
            0.3 + 0.7 * (0.5 + 0.5 * (time * 5.0).sin()).powi(3),
        ),
        _ => {
            let phase = time * 1.6 + (fx + fy) * 0.35;
            match base {
                Some(color) => scale(color, 0.3 + 0.7 * (0.5 + 0.5 * phase.sin())),
                None => hue_ramp((fx + fy) * 0.02 + time * 0.15),
            }
        }
    }
}

fn scale(color: Rgb, factor: f32) -> Rgb {
    let f = factor.clamp(0.0, 1.0);
    Rgb::new(
        (color.r as f32 * f) as u8,
        (color.g as f32 * f) as u8,
        (color.b as f32 * f) as u8,
    )
}

fn draw_matrix(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    snapshot: &Snapshot,
    selected: u8,
    draft: &ZoneState,
    time: f32,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(8, 10, 13));

    let zone = snapshot.zones.iter().find(|z| z.rows * z.cols >= 40);
    let (rows, cols) = zone
        .map(|z| (z.rows as usize, z.cols as usize))
        .unwrap_or((6, 15));
    let state = if zone.map(|z| z.id) == Some(selected) {
        draft.clone()
    } else {
        zone.and_then(|z| snapshot.state(z.id))
            .cloned()
            .unwrap_or_default()
    };

    let padding = 18.0;
    let gap = 5.0;
    let cell_w = (rect.width() - padding * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
    let cell_h = ((rect.height() - padding * 2.0 - gap * (rows as f32 - 1.0)) / rows as f32)
        .min(cell_w * 0.8);
    let total_h = cell_h * rows as f32 + gap * (rows as f32 - 1.0);
    let origin = egui::pos2(rect.left() + padding, rect.center().y - total_h / 2.0);

    let brightness = (state.brightness as f32 / 255.0).powf(0.62).max(0.18);
    for y in 0..rows {
        for x in 0..cols {
            let color = led_color(&state, x, y, cols, time);
            let scaled = scale(color, brightness);
            let min = egui::pos2(
                origin.x + x as f32 * (cell_w + gap),
                origin.y + y as f32 * (cell_h + gap),
            );
            let cell = egui::Rect::from_min_size(min, Vec2::new(cell_w, cell_h));
            let paint = color32(scaled);
            // glow
            painter.rect_filled(
                cell.expand(1.5),
                CornerRadius::same(6),
                Color32::from_rgba_unmultiplied(paint.r(), paint.g(), paint.b(), 26),
            );
            painter.rect_filled(cell, CornerRadius::same(6), paint);
            // brilho de keycap: faixa clara no topo, como no layout anterior
            let sheen =
                egui::Rect::from_min_size(cell.min, Vec2::new(cell.width(), cell.height() * 0.48));
            painter.rect_filled(
                sheen,
                CornerRadius {
                    nw: 6,
                    ne: 6,
                    sw: 0,
                    se: 0,
                },
                Color32::from_white_alpha(30),
            );
            painter.rect_stroke(
                cell,
                CornerRadius::same(6),
                Stroke::new(1.0, Color32::from_black_alpha(110)),
                egui::StrokeKind::Inside,
            );
        }
    }
}

fn draw_strip(ui: &mut egui::Ui, rect: egui::Rect, snapshot: &Snapshot, time: f32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(8, 10, 13));

    let zone = snapshot.zones.iter().find(|z| z.id == 4);
    let state = zone
        .and_then(|_| snapshot.state(4))
        .cloned()
        .unwrap_or_default();
    let leds = 16;
    let gap = 4.0;
    let width = (rect.width() - gap * (leds as f32 + 1.0)) / leds as f32;
    let brightness = (state.brightness as f32 / 255.0).powf(0.62).max(0.28);

    for index in 0..leds {
        let color = if state.effect == 0 {
            Rgb::new(10, 12, 15)
        } else if state.effect == 1 {
            crate::protocol::SIDE_LIGHT_PATTERN[index]
        } else {
            scale(led_color(&state, index, 0, leds, time), brightness)
        };
        let cell = egui::Rect::from_min_size(
            egui::pos2(
                rect.left() + gap + index as f32 * (width + gap),
                rect.top() + 5.0,
            ),
            Vec2::new(width, rect.height() - 10.0),
        );
        painter.rect_filled(cell, CornerRadius::same(3), color32(color));
    }
}
