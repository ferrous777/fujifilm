//! fuji2lr studio: drop a photo, adjust a recipe, and see it rendered as you go.
//!
//! Drag a JPEG, PNG or RAF onto the window to open it, a recipe file (.yaml) to pick from
//! its recipes, or a .cube LUT to use in place of the built-in film look. Export writes the
//! recipe on screen as a Lightroom preset beside the photo.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use fuji2lr::looks::{Look, Lut3d};
use fuji2lr::recipe::WhiteBalance;
use fuji2lr::recipe::{
    DynamicRange, GrainSize, Recipe, Sensor, Simulation, Strength, WhiteBalanceMode,
};
use fuji2lr::render::{Image, for_rendered_photo, render};
use fuji2lr::{PresetIds, compute_develop_settings, load_recipes, write_new_xmp};

/// The preview is rendered at most this many pixels on its long side.
const PREVIEW_SIDE: usize = 1600;
/// Where exported presets go, beside the photo.
const PRESET_FOLDER: &str = "Fuji2LR Presets";

fn main() -> eframe::Result {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("fuji2lr studio")
            .with_inner_size([1280.0, 820.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "fuji2lr studio",
        options,
        Box::new(move |cc| {
            let mut app = Studio::new(cc.egui_ctx.clone());
            for path in &args {
                app.open(path);
            }
            Ok(Box::new(app))
        }),
    )
}

/// A render for the worker: the latest one wins.
struct Job {
    generation: u64,
    photo: Arc<Image>,
    recipe: Recipe,
    lut: Option<Arc<Lut3d>>,
}

struct Studio {
    recipe: Recipe,
    recipes: Vec<Recipe>,
    recipe_file: Option<PathBuf>,
    photo: Option<Arc<Image>>,
    photo_path: Option<PathBuf>,
    lut: Option<Arc<Lut3d>>,
    lut_name: Option<String>,
    original: Option<egui::TextureHandle>,
    rendered: Option<egui::TextureHandle>,
    /// Where the before/after split sits, 0 (all after) to 1 (all before).
    split: f32,
    /// The newest render asked for; only its result is shown.
    generation: u64,
    jobs: Sender<Job>,
    results: Receiver<(u64, Image)>,
    status: String,
}

impl Studio {
    fn new(ctx: egui::Context) -> Self {
        let (jobs, job_rx) = channel::<Job>();
        let (result_tx, results) = channel();
        std::thread::spawn(move || {
            while let Ok(mut job) = job_rx.recv() {
                // Skip to the newest request; older ones are already out of date.
                while let Ok(newer) = job_rx.try_recv() {
                    job = newer;
                }
                let settings = for_rendered_photo(compute_develop_settings(&job.recipe));
                let look = Look::for_simulation(job.recipe.base_simulation);
                let image = render(&job.photo, &settings, &look, job.lut.as_deref());
                if result_tx.send((job.generation, image)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self {
            recipe: Recipe::new("My Recipe", Simulation::ClassicChrome),
            recipes: Vec::new(),
            recipe_file: None,
            photo: None,
            photo_path: None,
            lut: None,
            lut_name: None,
            original: None,
            rendered: None,
            split: 0.0,
            generation: 0,
            jobs,
            results,
            status: "Drop a photo, a recipe file or a .cube LUT onto the window.".into(),
        }
    }

    /// Opens whatever was dropped or named on the command line.
    fn open(&mut self, path: &Path) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let result = match ext.as_str() {
            "yaml" | "yml" => load_recipes(path).map(|recipes| {
                self.recipe = recipes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| self.recipe.clone());
                self.status = format!("{} recipes from {}", recipes.len(), file_name(path));
                self.recipes = recipes;
                self.recipe_file = Some(path.to_path_buf());
            }),
            "cube" => Lut3d::load(path).map(|lut| {
                self.lut = Some(Arc::new(lut));
                self.lut_name = Some(file_name(path));
                self.status = format!("Using {} in place of the built-in look", file_name(path));
            }),
            _ => Image::open(path).map(|photo| {
                self.photo = Some(Arc::new(photo.downscaled(PREVIEW_SIDE)));
                self.photo_path = Some(path.to_path_buf());
                self.original = None;
                self.rendered = None;
                self.status = file_name(path);
            }),
        };
        if let Err(e) = result {
            self.status = format!("Couldn't open {}: {e:#}", file_name(path));
        }
        self.request_render();
    }

    fn request_render(&mut self) {
        let Some(photo) = &self.photo else { return };
        self.generation += 1;
        let _ = self.jobs.send(Job {
            generation: self.generation,
            photo: photo.clone(),
            recipe: self.recipe.clone(),
            lut: self.lut.clone(),
        });
    }

    /// Writes the recipe as a preset into a "Fuji2LR Presets" folder beside the photo, never
    /// replacing a file, so a photo's own Lightroom sidecar is safe whatever the recipe's name.
    fn export(&mut self) {
        let dir = self
            .photo_path
            .as_deref()
            .and_then(Path::parent)
            .or(self.recipe_file.as_deref().and_then(Path::parent))
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(PRESET_FOLDER);
        let xmp = fuji2lr::recipe_to_xmp(&self.recipe, "Fuji2LR", &PresetIds::random());
        self.status = match write_new_xmp(&xmp, &dir, &self.recipe.preset_name) {
            Ok(path) if self.lut.is_some() => format!(
                "Wrote {}, without the LUT: a Lightroom preset can't carry one, so it uses the {} profile.",
                path.display(),
                self.recipe.base_simulation
            ),
            Ok(path) => format!("Wrote {}", path.display()),
            Err(e) => format!("Couldn't write the preset: {e:#}"),
        };
    }

    fn controls(&mut self, ui: &mut egui::Ui) -> bool {
        let r = &mut self.recipe;
        let mut changed = false;

        if !self.recipes.is_empty() {
            let current = r.preset_name.clone();
            egui::ComboBox::from_label("Recipe")
                .selected_text(&current)
                .show_ui(ui, |ui| {
                    for recipe in &self.recipes {
                        if ui
                            .selectable_label(recipe.preset_name == current, &recipe.preset_name)
                            .clicked()
                        {
                            *r = recipe.clone();
                            changed = true;
                        }
                    }
                });
        }
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut r.preset_name);
        });
        ui.separator();

        changed |= combo(
            ui,
            "Film simulation",
            &mut r.base_simulation,
            &Simulation::ALL,
            |s| s.name().into(),
        );
        changed |= combo(
            ui,
            "Sensor",
            &mut r.sensor_generation,
            &[Sensor::XTransIII, Sensor::XTransIV, Sensor::XTransV],
            |s| s.name().into(),
        );
        changed |= combo(
            ui,
            "Dynamic range",
            &mut r.dynamic_range,
            &[
                DynamicRange::Dr100,
                DynamicRange::Dr200,
                DynamicRange::Dr400,
                DynamicRange::Auto,
            ],
            |d| match d {
                DynamicRange::Dr100 => "DR100".into(),
                DynamicRange::Dr200 => "DR200".into(),
                DynamicRange::Dr400 => "DR400".into(),
                DynamicRange::Auto => "Auto".into(),
            },
        );
        ui.label(
            egui::RichText::new(
                "Dynamic range changes raw exposure only; the preview shows tone and colour.",
            )
            .small()
            .weak(),
        );

        ui.separator();
        changed |= white_balance_controls(ui, &mut r.white_balance);

        ui.separator();
        ui.strong("Tone and colour");
        changed |= slider(ui, "Highlights", &mut r.tone_curve.highlights, -2, 4);
        changed |= slider(ui, "Shadows", &mut r.tone_curve.shadows, -2, 4);
        changed |= slider(ui, "Color", &mut r.color, -4, 4);
        changed |= slider(ui, "Clarity", &mut r.clarity, -5, 5);
        changed |= slider(ui, "Sharpness", &mut r.sharpness, -4, 4);
        changed |= slider(ui, "Noise reduction", &mut r.noise_reduction, -4, 4);

        ui.separator();
        ui.strong("Effects");
        let strengths = [Strength::Off, Strength::Weak, Strength::Strong];
        let strength_name = |s: &Strength| format!("{s:?}");
        changed |= combo(
            ui,
            "Grain",
            &mut r.grain_effect.roughness,
            &strengths,
            strength_name,
        );
        changed |= combo(
            ui,
            "Grain size",
            &mut r.grain_effect.size,
            &[GrainSize::Small, GrainSize::Large],
            |g| format!("{g:?}"),
        );
        changed |= combo(
            ui,
            "Color Chrome Effect",
            &mut r.color_chrome_effect,
            &strengths,
            strength_name,
        );
        changed |= combo(
            ui,
            "Color Chrome FX Blue",
            &mut r.color_chrome_fx_blue,
            &strengths,
            strength_name,
        );

        ui.separator();
        if let Some(name) = self.lut_name.clone() {
            ui.horizontal(|ui| {
                ui.label(format!("LUT: {name} (preview only)")).on_hover_text(
                    "Lightroom presets can't carry a LUT; Export uses the simulation's profile.",
                );
                if ui.button("Use built-in look").clicked() {
                    self.lut = None;
                    self.lut_name = None;
                    changed = true;
                }
            });
        }
        if ui.button("Export Lightroom preset").clicked() {
            self.export();
        }
        changed
    }

    fn photo_view(&mut self, ui: &mut egui::Ui) {
        let (Some(rendered), Some(original)) = (&self.rendered, &self.original) else {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new("Drop a photo here").size(22.0).weak());
            });
            return;
        };
        // Fit the photo to the space, centred, leaving a line for the hint below.
        let area = ui.available_rect_before_wrap();
        let room = egui::vec2(area.width(), (area.height() - 32.0).max(1.0));
        let size = rendered.resolution_vec2();
        let shown = size * (room.x / size.x).min(room.y / size.y);
        let rect = egui::Rect::from_center_size(
            egui::pos2(area.center().x, area.top() + room.y / 2.0),
            shown,
        );
        let response = ui.allocate_rect(
            egui::Rect::from_min_size(area.min, room),
            egui::Sense::click_and_drag(),
        );
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let painter = ui.painter_at(rect);
        painter.image(rendered.id(), rect, uv, egui::Color32::WHITE);
        // Before on the left of the split, after on the right.
        if let Some(pos) = response.interact_pointer_pos() {
            self.split = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        }
        if self.split > 0.0 {
            let x = rect.left() + rect.width() * self.split;
            let left = egui::Rect::from_min_max(rect.min, egui::pos2(x, rect.bottom()));
            let left_uv =
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(self.split, 1.0));
            painter.image(original.id(), left, left_uv, egui::Color32::WHITE);
            painter.vline(
                x,
                rect.y_range(),
                egui::Stroke::new(2.0, egui::Color32::WHITE),
            );
        }
        ui.horizontal(|ui| {
            ui.label("Drag across the photo to compare with the original.");
            if ui.button("Reset").clicked() {
                self.split = 0.0;
            }
        });
    }
}

impl eframe::App for Studio {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for path in dropped {
            self.open(&path);
        }
        while let Ok((generation, image)) = self.results.try_recv() {
            // A render for an older request (another photo, an earlier setting) never shows.
            if is_current(generation, self.generation) {
                self.rendered =
                    Some(ctx.load_texture("rendered", to_color_image(&image), Default::default()));
            }
        }
        // A let chain is fine here: the studio needs Rust 1.95 for egui anyway.
        if self.original.is_none()
            && let Some(photo) = &self.photo
        {
            self.original =
                Some(ctx.load_texture("original", to_color_image(photo), Default::default()));
        }

        egui::Panel::left("controls")
            .resizable(false)
            .exact_size(320.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("fuji2lr studio");
                    ui.add_space(4.0);
                    if self.controls(ui) {
                        self.request_render();
                    }
                });
            });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.label(&self.status);
        });
        egui::CentralPanel::default().show(ui, |ui| self.photo_view(ui));
    }
}

/// White balance: mode, an optional temperature, and the red/blue shift. Nothing changes
/// unless the user changes it; a recipe's temperature override survives being shown.
fn white_balance_controls(ui: &mut egui::Ui, wb: &mut WhiteBalance) -> bool {
    ui.strong("White balance");
    let mut changed = combo(
        ui,
        "Mode",
        &mut wb.mode,
        &[
            WhiteBalanceMode::Auto,
            WhiteBalanceMode::Daylight,
            WhiteBalanceMode::Shade,
            WhiteBalanceMode::Fluorescent1,
            WhiteBalanceMode::Fluorescent2,
            WhiteBalanceMode::Fluorescent3,
            WhiteBalanceMode::Incandescent,
            WhiteBalanceMode::Underwater,
            WhiteBalanceMode::Kelvin,
        ],
        |m| format!("{m:?}"),
    );
    // Kelvin needs a temperature: switching to it starts at 5500 K. Other modes may override
    // theirs with the checkbox.
    if changed && wb.mode == WhiteBalanceMode::Kelvin && wb.temperature.is_none() {
        wb.temperature = Some(5500);
    }
    let mut overriding = wb.temperature.is_some();
    if wb.mode != WhiteBalanceMode::Kelvin
        && ui.checkbox(&mut overriding, "Set temperature").changed()
    {
        wb.temperature = overriding.then_some(5500);
        changed = true;
    }
    if let Some(kelvin) = wb.temperature.as_mut() {
        changed |= ui
            .add(
                egui::Slider::new(kelvin, 2500..=10000)
                    .text("Kelvin")
                    .step_by(50.0),
            )
            .changed();
    }
    changed |= slider(ui, "Red shift", &mut wb.shift_red, -9, 9);
    changed |= slider(ui, "Blue shift", &mut wb.shift_blue, -9, 9);
    changed
}

/// Whether a finished render is for the newest request.
fn is_current(generation: u64, newest: u64) -> bool {
    generation == newest
}

fn combo<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    options: &[T],
    name: impl Fn(&T) -> String,
) -> bool {
    let mut changed = false;
    egui::ComboBox::from_label(label)
        .selected_text(name(value))
        .width(170.0)
        .show_ui(ui, |ui| {
            for option in options {
                if ui.selectable_label(option == value, name(option)).clicked() && option != value {
                    *value = *option;
                    changed = true;
                }
            }
        });
    changed
}

fn slider(ui: &mut egui::Ui, label: &str, value: &mut i64, min: i64, max: i64) -> bool {
    ui.add(egui::Slider::new(value, min..=max).text(label))
        .changed()
}

fn to_color_image(image: &Image) -> egui::ColorImage {
    egui::ColorImage::from_rgb([image.width, image.height], &image.to_rgb8())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showing_the_controls_keeps_a_temperature_override() {
        let mut wb = WhiteBalance {
            mode: WhiteBalanceMode::Daylight,
            temperature: Some(6200),
            shift_red: 1,
            shift_blue: -2,
        };
        let before = wb.clone();
        let mut changed = true;
        egui::__run_test_ui(|ui| changed = white_balance_controls(ui, &mut wb));
        assert!(!changed, "drawing alone changes nothing");
        assert_eq!(wb.temperature, before.temperature);
        assert_eq!(
            (wb.mode, wb.shift_red, wb.shift_blue),
            (before.mode, before.shift_red, before.shift_blue)
        );

        let mut plain = WhiteBalance {
            mode: WhiteBalanceMode::Shade,
            ..Default::default()
        };
        egui::__run_test_ui(|ui| changed = white_balance_controls(ui, &mut plain));
        assert!(!changed);
        assert_eq!(plain.temperature, None, "no override appears by itself");
    }

    #[test]
    fn exporting_a_shown_override_keeps_it() {
        let mut recipe = Recipe::new("Warm", Simulation::Provia);
        recipe.white_balance = WhiteBalance {
            mode: WhiteBalanceMode::Daylight,
            temperature: Some(6200),
            ..Default::default()
        };
        egui::__run_test_ui(|ui| {
            white_balance_controls(ui, &mut recipe.white_balance);
        });
        let xmp = fuji2lr::recipe_to_xmp(&recipe, "Fuji2LR", &PresetIds::random());
        assert!(xmp.contains("6200"), "{xmp}");
    }

    #[test]
    fn only_the_newest_render_is_shown() {
        // Photo A's render (1) finishing after photo B was asked for (2) is dropped.
        assert!(!is_current(1, 2));
        assert!(is_current(2, 2));
    }
}
