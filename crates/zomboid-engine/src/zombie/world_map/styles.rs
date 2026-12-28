//! zombie.worldMap.styles: the layers a UIWorldMap is drawn with, and the lists the Lua API objects keep over them.
//! What the layers draw is WorldMapRenderer.Drawer's (map_features.rs).
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::zombie::core::math::pz_math::{self, clamp};

/// zombie.worldMap.styles.WorldMapStyleLayer.ColorStop
#[derive(Clone, Debug, PartialEq)]
pub struct ColorStop {
    pub zoom: f32,
    pub rgba: [i32; 4],
}

/// zombie.worldMap.styles.WorldMapStyleLayer.FloatStop
#[derive(Clone, Debug, PartialEq)]
pub struct FloatStop {
    pub zoom: f32,
    pub f: f32,
}

/// zombie.worldMap.styles.WorldMapStyleLayer.TextureStop; its `texture` is what `texture_path` names
#[derive(Clone, Debug, PartialEq)]
pub struct TextureStop {
    pub zoom: f32,
    pub texture_path: Option<String>,
    /// The TextureScaling constant's name: `IsoGridSquare` or `ScreenPixel`
    pub scaling: &'static str,
}

/// A stop's zoom, clamped by the setters
pub trait Stop {
    fn zoom(&mut self) -> &mut f32;
    fn set_zoom(&mut self, zoom: f32) {
        *self.zoom() = clamp(zoom, 0.0f32, 24.0f32);
    }
}
impl Stop for ColorStop {
    fn zoom(&mut self) -> &mut f32 {
        &mut self.zoom
    }
}
impl Stop for FloatStop {
    fn zoom(&mut self) -> &mut f32 {
        &mut self.zoom
    }
}
impl Stop for TextureStop {
    fn zoom(&mut self) -> &mut f32 {
        &mut self.zoom
    }
}

/// zombie.worldMap.styles.WorldMapStyleLayer.findStop
fn find_stop<S>(zoom: f32, stops: &[S], zoom_of: impl Fn(&S) -> f32) -> i32 {
    if stops.is_empty() {
        return -2;
    }
    if zoom <= zoom_of(&stops[0]) {
        return -1;
    }
    for i in 0..stops.len() - 1 {
        if zoom <= zoom_of(&stops[i + 1]) {
            return i as i32;
        }
    }
    stops.len() as i32 - 1
}

/// What evalColor, evalFloat and evalTextureStop share: the two stops around the zoom and how far between them it is
fn stops_around<S>(zoom: f32, stops: &[S], zoom_of: impl Fn(&S) -> f32) -> (usize, usize, f32) {
    let stop_index = find_stop(zoom, stops, &zoom_of);
    let i1 = if stop_index == -1 { 0 } else { stop_index } as usize;
    let i2 = (stop_index + 1).min(stops.len() as i32 - 1) as usize;
    let (z1, z2) = (zoom_of(&stops[i1]), zoom_of(&stops[i2]));
    let alpha = if i1 == i2 {
        1.0
    } else {
        (clamp(zoom, z1, z2) - z1) / (z2 - z1)
    };
    (i1, i2, alpha)
}

/// zombie.worldMap.styles.WorldMapStyleLayer.evalColor(float, ArrayList)
pub fn eval_color(zoom: f32, stops: &[ColorStop]) -> [f32; 4] {
    if stops.is_empty() {
        return [1.0; 4];
    }
    let (i1, i2, alpha) = stops_around(zoom, stops, |s| s.zoom);
    std::array::from_fn(|c| {
        pz_math::lerp(stops[i1].rgba[c] as f32, stops[i2].rgba[c] as f32, alpha) / 255.0f32
    })
}

/// zombie.worldMap.styles.WorldMapStyleLayer.evalFloat(float, ArrayList, float)
pub fn eval_float(zoom: f32, stops: &[FloatStop], empty_value: f32) -> f32 {
    if stops.is_empty() {
        return empty_value;
    }
    let (i1, i2, alpha) = stops_around(zoom, stops, |s| s.zoom);
    pz_math::lerp(stops[i1].f, stops[i2].f, alpha)
}

/// zombie.worldMap.styles.WorldMapStyleLayer.evalTextureStop
pub fn eval_texture_stop(zoom: f32, stops: &[TextureStop]) -> Option<&TextureStop> {
    if stops.is_empty() {
        return None;
    }
    let (i1, i2, alpha) = stops_around(zoom, stops, |s| s.zoom);
    let (stop1, stop2) = (&stops[i1], &stops[i2]);
    if i1 == i2 {
        return (zoom >= stop1.zoom).then_some(stop1);
    }
    if zoom < stop1.zoom || zoom > stop2.zoom {
        return None;
    }
    Some(if alpha < 0.5 { stop1 } else { stop2 })
}

/// The classes that extend zombie.worldMap.styles.WorldMapStyleLayer
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerKind {
    Line,
    Polygon,
    Pyramid,
    Text,
    Texture,
}

impl LayerKind {
    /// getTypeString
    pub fn type_string(self) -> &'static str {
        match self {
            LayerKind::Line => "Line",
            LayerKind::Polygon => "Polygon",
            LayerKind::Pyramid => "Pyramid",
            LayerKind::Text => "Text",
            LayerKind::Texture => "Texture",
        }
    }
}

/// zombie.worldMap.styles.WorldMapStyleLayer with the fields of its subclasses
#[derive(Debug)]
pub struct StyleLayer {
    pub kind: LayerKind,
    pub id: RefCell<Option<String>>,
    pub min_zoom: Cell<f32>,
    /// filterKey and filterValue
    pub filter: RefCell<(Option<String>, Option<String>)>,
    pub fill: RefCell<Vec<ColorStop>>,
    /// A line's lineWidth, a polygon's scale
    pub floats: RefCell<Vec<FloatStop>>,
    pub texture: RefCell<Vec<TextureStop>>,
    /// worldX1, worldY1, worldX2, worldY2
    pub world: Cell<[i32; 4]>,
    pub use_world_bounds: Cell<bool>,
    pub tile: Cell<bool>,
    /// A pyramid's fileName
    pub file_name: RefCell<Option<String>>,
    /// A text's font (the UIFont constant's name) and lineHeight
    pub font: RefCell<Option<&'static str>>,
    pub line_height: Cell<i32>,
}

impl StyleLayer {
    pub fn new(kind: LayerKind, id: Option<String>) -> StyleLayer {
        StyleLayer {
            kind,
            id: RefCell::new(id),
            min_zoom: Cell::new(0.0),
            filter: RefCell::new((None, None)),
            fill: RefCell::new(Vec::new()),
            floats: RefCell::new(Vec::new()),
            texture: RefCell::new(Vec::new()),
            world: Cell::new([0; 4]),
            use_world_bounds: Cell::new(false),
            tile: Cell::new(false),
            file_name: RefCell::new(None),
            font: RefCell::new(Some("Handwritten")),
            line_height: Cell::new(40),
        }
    }

    /// zombie.worldMap.styles.WorldMapStyleLayer.ignoreFeatures
    pub fn ignore_features(&self) -> bool {
        matches!(
            self.kind,
            LayerKind::Pyramid | LayerKind::Text | LayerKind::Texture
        )
    }

    /// zombie.worldMap.styles.WorldMapStyleLayer.evalColor(RenderArgs, fill)
    pub fn eval_fill(&self, zoom: f32) -> [f32; 4] {
        eval_color(zoom, &self.fill.borrow())
    }

    /// zombie.worldMap.styles.WorldMapTextStyleLayer.calculateScale; `font_height` is
    /// `TextManager.instance.getFontHeight(this.getFont())`
    pub fn calculate_scale(&self, font_height: i32) -> f32 {
        self.line_height.get() as f32 / font_height as f32
    }
}

/// zombie.worldMap.styles.WorldMapStyle: its layers. NOT PORTED: `copyFrom`. Its listeners (the API objects' own lists
/// of the same layers, in the same order) are read off this list: a WorldMapStyleV1 and a WorldMapStyleV2 give each
/// layer one object. They part only after a `moveLayer` whose `add` threw, which leaves the layer in the listeners'
/// lists: not followed.
#[derive(Debug, Default)]
pub struct WorldMapStyle {
    pub layers: RefCell<Vec<Rc<StyleLayer>>>,
}

impl WorldMapStyle {
    /// WorldMapStyle.addLayer
    pub fn add_layer(&self, layer: StyleLayer) -> Rc<StyleLayer> {
        let layer = Rc::new(layer);
        self.layers.borrow_mut().push(layer.clone());
        layer
    }

    /// zombie.worldMap.styles.WorldMapStyle.getLayerByID. `layerByName` keeps the last layer put under an id: read off
    /// the list, last first (they part when a layer under a repeated id is removed: the original then finds none).
    pub fn get_layer_by_id(&self, id: Option<&str>) -> Option<Rc<StyleLayer>> {
        let layers = self.layers.borrow();
        let found = layers.iter().rev().find(|l| l.id.borrow().as_deref() == id);
        found.cloned()
    }

    /// zombie.worldMap.styles.WorldMapStyle.getDefaultTextLayer: `text-note`, Handwritten, 40 high, black (made anew
    /// each time: nothing changes the original's)
    pub fn get_default_text_layer(&self) -> Rc<StyleLayer> {
        let layer = StyleLayer::new(LayerKind::Text, Some("text-note".to_owned()));
        layer.fill.borrow_mut().push(ColorStop {
            zoom: 0.0,
            rgba: [0, 0, 0, 255],
        });
        Rc::new(layer)
    }

    /// zombie.worldMap.styles.WorldMapStyle.getTextStyleLayerOrDefault
    pub fn get_text_style_layer_or_default(&self, id: Option<&str>) -> Rc<StyleLayer> {
        self.get_layer_by_id(id)
            .filter(|l| l.kind == LayerKind::Text)
            .unwrap_or_else(|| self.get_default_text_layer())
    }

    /// WorldMapStyleV1.indexOfLayer(String): `layer.id.equals(id)`; the outer `None` where a layer's id is
    /// null, which throws
    pub fn index_of(&self, id: Option<&str>) -> Option<Option<usize>> {
        for (i, layer) in self.layers.borrow().iter().enumerate() {
            match layer.id.borrow().as_deref() {
                None => return None,
                own if own == id => return Some(Some(i)),
                _ => {}
            }
        }
        Some(None)
    }
}

/// `list.add(indexTo, list.remove(indexFrom))` of an ArrayList; `None` where it throws. What was removed before the
/// `add` threw stays removed.
pub fn move_in<T>(list: &mut Vec<T>, from: i32, to: i32) -> Option<()> {
    let item = remove_from(list, from)?;
    let to = usize::try_from(to).ok().filter(|to| *to <= list.len())?;
    list.insert(to, item);
    Some(())
}

/// `list.remove(int)` of an ArrayList; `None` where it throws
pub fn remove_from<T>(list: &mut Vec<T>, index: i32) -> Option<T> {
    let index = usize::try_from(index).ok().filter(|i| *i < list.len())?;
    Some(list.remove(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_between_two_stops_is_mixed_and_clamped_outside() {
        let stops = [
            ColorStop {
                zoom: 10.0,
                rgba: [0, 0, 0, 0],
            },
            ColorStop {
                zoom: 12.0,
                rgba: [255, 51, 0, 255],
            },
        ];
        assert_eq!(eval_color(5.0, &stops), [0.0; 4]);
        assert_eq!(eval_color(11.0, &stops), [0.5, 0.1, 0.0, 0.5]);
        assert_eq!(eval_color(20.0, &stops), [1.0, 0.2, 0.0, 1.0]);
        assert_eq!(eval_color(20.0, &[]), [1.0; 4]);
    }

    #[test]
    fn a_texture_shows_only_from_its_first_stop_on() {
        let stop = |zoom, path: Option<&str>| TextureStop {
            zoom,
            texture_path: path.map(str::to_owned),
            scaling: "IsoGridSquare",
        };
        let stops = [stop(11.0, None), stop(15.0, Some("a"))];
        assert!(eval_texture_stop(10.0, &stops).is_none());
        assert_eq!(eval_texture_stop(12.0, &stops), Some(&stops[0]));
        assert_eq!(eval_texture_stop(14.0, &stops), Some(&stops[1]));
        assert_eq!(eval_texture_stop(24.0, &stops), Some(&stops[1]));
    }

    #[test]
    fn a_text_symbol_without_a_text_layer_gets_the_default_one() {
        let style = WorldMapStyle::default();
        style.add_layer(StyleLayer::new(LayerKind::Line, Some("x".to_owned())));
        let layer = style.get_text_style_layer_or_default(Some("x"));
        assert_eq!(layer.id.borrow().as_deref(), Some("text-note"));
        assert_eq!(layer.calculate_scale(80), 0.5);
    }
}
