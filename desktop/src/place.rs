use serde::{Deserialize, Serialize};
use std::path::Path;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::window::{Window, WindowBuilder};

/// Where the window was and how large.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    width: f64,
    height: f64,
    at: Option<(i32, i32)>,
    maximized: bool,
}
impl Default for Place {
    fn default() -> Self {
        Self { width: 1320.0, height: 860.0, at: None, maximized: false }
    }
}
impl Place {
    pub fn read(folder: &Path) -> Self {
        let kept: Self = std::fs::read(folder.join("window.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        Self { width: kept.width.clamp(720.0, 8000.0), height: kept.height.clamp(480.0, 5000.0), ..kept }
    }
    pub fn write(&self, folder: &Path) {
        let _ = std::fs::write(folder.join("window.json"), serde_json::to_vec(self).unwrap_or_default());
    }
    pub fn of(window: &Window) -> Self {
        let size: LogicalSize<f64> = window.inner_size().to_logical(window.scale_factor());
        // Its place while it was maximized or minimized would put it out of sight.
        let plain = !window.is_maximized() && !window.is_minimized();
        let normal = Self::default();
        let (width, height) = if plain { (size.width, size.height) } else { (normal.width, normal.height) };
        let on_screen = |p: &PhysicalPosition<i32>| {
            window.available_monitors().any(|m| {
                let (o, s) = (m.position(), m.size());
                p.x >= o.x - 20 && p.y >= o.y - 20 && p.x < o.x + s.width as i32 - 80 && p.y < o.y + s.height as i32 - 80
            })
        };
        Self { width, height, at: window.outer_position().ok().filter(|p| plain && on_screen(p)).map(|p| (p.x, p.y)), maximized: window.is_maximized() }
    }
    pub fn apply(&self, b: WindowBuilder) -> WindowBuilder {
        let b = b.with_inner_size(LogicalSize::new(self.width, self.height)).with_min_inner_size(LogicalSize::new(720.0, 480.0)).with_maximized(self.maximized);
        match self.at {
            Some((x, y)) => b.with_position(PhysicalPosition::new(x, y)),
            None => b,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_or_strange_file_does_no_harm() {
        let d = std::env::temp_dir().join(format!("place-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(Place::read(&d), Place::default());
        std::fs::write(d.join("window.json"), "{ no").unwrap();
        assert_eq!(Place::read(&d), Place::default());
        std::fs::write(d.join("window.json"), r#"{"width":3,"height":99999}"#).unwrap();
        let p = Place::read(&d);
        assert_eq!((p.width, p.height), (720.0, 5000.0));
        let kept = Place { width: 900.0, height: 700.0, at: Some((-1200, 40)), maximized: true };
        kept.write(&d);
        assert_eq!(Place::read(&d), kept);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
