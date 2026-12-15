//! The families available to a [`FontPicker`](super::FontPicker). The text
//! system lists the families it can draw. Their font files supply the weights,
//! styles, and OpenType features.

use std::{collections::BTreeMap, ops::RangeInclusive, sync::Arc};

use gpui::{App, FontWeight, SharedString, Task};

use super::features::FontFeature;

/// A face in a font family with a particular weight and style.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    weight: FontWeight,
    italic: bool,
    monospace: bool,
    /// The weights a variable face spans along its `wght` axis.
    weight_range: Option<(f32, f32)>,
    /// The optional OpenType features the face's `GSUB` and `GPOS` tables
    /// list.
    features: Vec<FontFeature>,
}

impl FontFace {
    /// Returns the weight of this face. For a variable face this is the default
    /// weight.
    pub fn weight(&self) -> FontWeight {
        self.weight
    }

    /// Whether the face is italic or oblique.
    pub fn is_italic(&self) -> bool {
        self.italic
    }

    /// Whether every character in the face is as wide as the others.
    pub fn is_monospace(&self) -> bool {
        self.monospace
    }

    /// The weights a variable face can be drawn at, along its `wght` axis.
    pub fn weight_range(&self) -> Option<RangeInclusive<FontWeight>> {
        self.weight_range
            .map(|(min, max)| FontWeight(min)..=FontWeight(max))
    }

    /// Returns the optional OpenType features of this face and any names
    /// supplied by the font. Examples include ligatures and stylistic sets.
    pub fn features(&self) -> &[FontFeature] {
        &self.features
    }

    /// Reads a face from a font file's data. `None` when the data is not a
    /// font this parser reads.
    fn read(data: &[u8], index: u32) -> Option<Self> {
        let face = ttf_parser::Face::parse(data, index).ok()?;
        let weight_range = face
            .variation_axes()
            .into_iter()
            .find(|axis| axis.tag == ttf_parser::Tag::from_bytes(b"wght"))
            .map(|axis| (axis.min_value, axis.max_value));
        let names = feature_names(&face);
        let mut features: Vec<FontFeature> = Vec::new();
        for table in [face.tables().gsub, face.tables().gpos]
            .into_iter()
            .flatten()
        {
            for feature in table.features {
                let tag = feature.tag.to_string();
                let Some(feature) = FontFeature::optional(&tag) else {
                    continue;
                };
                if !features.iter().any(|known| known.tag() == feature.tag()) {
                    let name = names.iter().find(|(named, _)| *named == tag);
                    features.push(feature.with_name(name.map(|(_, name)| name.clone())));
                }
            }
        }
        features.sort_by_key(FontFeature::order);
        Some(Self {
            weight: FontWeight(face.weight().to_number() as f32),
            italic: face.is_italic() || face.is_oblique(),
            monospace: face.is_monospaced() || has_even_advances(&face),
            weight_range,
            features,
        })
    }
}

/// The names a font gives its stylistic sets and character variants, by
/// feature tag, from the feature parameters in its `GSUB` table.
fn feature_names(face: &ttf_parser::Face) -> Vec<(String, SharedString)> {
    let Some(gsub) = face.raw_face().table(ttf_parser::Tag::from_bytes(b"GSUB")) else {
        return Vec::new();
    };
    let u16_at = |offset: usize| {
        gsub.get(offset..offset + 2)
            .map(|bytes| usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
    };
    // Follow the header's FeatureList offset. Each record contains a tag and an
    // offset to the feature table. The table starts with an offset to its
    // parameters. Both parameter types store the name ID at byte 2.
    let Some(list) = u16_at(6).filter(|offset| *offset != 0) else {
        return Vec::new();
    };
    let count = u16_at(list).unwrap_or(0);
    let mut names = Vec::new();
    for ix in 0..count {
        let record = list + 2 + ix * 6;
        let Some(tag) = gsub.get(record..record + 4) else {
            break;
        };
        if !(tag.starts_with(b"ss") || tag.starts_with(b"cv")) {
            continue;
        }
        let tag = String::from_utf8_lossy(tag).into_owned();
        let name = u16_at(record + 4)
            .map(|offset| list + offset)
            .and_then(|feature| {
                let params = u16_at(feature).filter(|offset| *offset != 0)?;
                u16_at(feature + params + 2)
            })
            .and_then(|id| font_name(face, id as u16));
        if let Some(name) = name {
            names.push((tag, name));
        }
    }
    names
}

/// The font's name with `id` in its `name` table, in English when it has
/// several.
fn font_name(face: &ttf_parser::Face, id: u16) -> Option<SharedString> {
    // IDs below 256 are the font's own names, never a feature's.
    if id < 256 {
        return None;
    }
    let mut found = None;
    for name in face.names() {
        if name.name_id != id {
            continue;
        }
        let Some(text) = name.to_string() else {
            continue;
        };
        if name.language_id == 0x0409 {
            return Some(text.into());
        }
        found.get_or_insert(text);
    }
    found.map(SharedString::from)
}

/// Whether narrow and wide letters advance the same distance, for monospace
/// fonts that leave their `post` table's fixed-pitch flag unset.
fn has_even_advances(face: &ttf_parser::Face) -> bool {
    let advance = |c| {
        face.glyph_index(c)
            .and_then(|glyph| face.glyph_hor_advance(glyph))
    };
    match (advance('i'), advance('M'), advance('W'), advance('.')) {
        (Some(i), Some(m), Some(w), Some(dot)) => i == m && m == w && w == dot,
        _ => false,
    }
}

/// A named family of font faces.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFamily {
    name: SharedString,
    faces: Vec<FontFace>,
    added: bool,
}

/// Offer these two weights if the family's files can't be read. Most families
/// have both and the text system picks the nearest face.
const FALLBACK_WEIGHTS: [FontWeight; 2] = [FontWeight::NORMAL, FontWeight::BOLD];

impl FontFamily {
    /// The family's name, as the text system knows it.
    pub fn name(&self) -> &SharedString {
        &self.name
    }

    /// The family's faces. Empty when the text system lists the family but
    /// its files could not be read.
    pub fn faces(&self) -> &[FontFace] {
        &self.faces
    }

    /// Whether the family's fonts were added at run time, with
    /// [`FontCatalog::add_fonts`], rather than installed.
    pub fn is_added(&self) -> bool {
        self.added
    }

    /// Whether every face of the family is monospaced.
    pub fn is_monospace(&self) -> bool {
        !self.faces.is_empty() && self.faces.iter().all(FontFace::is_monospace)
    }

    /// Whether the family has an italic or oblique face.
    pub fn has_italic(&self) -> bool {
        self.faces.iter().any(FontFace::is_italic)
    }

    /// Returns the available weights from lightest to heaviest. Each face
    /// contributes its weight. A variable face also contributes the standard
    /// weights (100, 200 … 900) within its `wght` range.
    pub fn weights(&self) -> Vec<FontWeight> {
        if self.faces.is_empty() {
            return FALLBACK_WEIGHTS.to_vec();
        }
        let mut weights: Vec<u16> = Vec::new();
        for face in &self.faces {
            weights.push(face.weight.0.round() as u16);
            if let Some((min, max)) = face.weight_range {
                weights.extend(
                    (1..=9)
                        .map(|step| step * 100)
                        .filter(|weight| (min..=max).contains(&(*weight as f32))),
                );
            }
        }
        weights.sort_unstable();
        weights.dedup();
        weights
            .into_iter()
            .map(|weight| FontWeight(weight as f32))
            .collect()
    }

    /// The weight among [`Self::weights`] nearest to `weight`.
    pub fn nearest_weight(&self, weight: FontWeight) -> FontWeight {
        self.weights()
            .into_iter()
            .min_by(|a, b| (a.0 - weight.0).abs().total_cmp(&(b.0 - weight.0).abs()))
            .unwrap_or(FontWeight::NORMAL)
    }

    /// Returns the optional OpenType features available on any face of
    /// this family in a stable order. Examples include ligatures and stylistic
    /// sets.
    pub fn features(&self) -> Vec<FontFeature> {
        let mut features: Vec<FontFeature> = self
            .faces
            .iter()
            .flat_map(|face| face.features.iter().cloned())
            .collect();
        // One of each, keeping a name a face gives it.
        features.sort_by_key(|feature| (feature.order(), feature.name().is_none()));
        features.dedup_by(|a, b| a.tag() == b.tag());
        features
    }
}

/// An alphabetical list of the font families available in a picker.
///
/// [`FontCatalog::load`] lists the families the platform can draw and reads
/// their faces from installed font files. For bundled fonts or a fixed set of
/// test fonts, use [`FontCatalog::from_fonts`] to read the faces directly from
/// font data.
///
/// A catalog is cheap to clone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontCatalog {
    families: Arc<Vec<FontFamily>>,
}

impl FontCatalog {
    /// Lists the families the text system can draw.
    ///
    /// The background executor gets the family names from the text system and
    /// reads weights, styles, and features from installed font files. Names
    /// include fonts registered with `add_fonts` before the task runs.
    ///
    /// If the task cannot find the files for a family, the catalog lists it
    /// without faces until [`Self::add_fonts`] reads them. This can happen when
    /// an application registers its own font data.
    pub fn load(cx: &App) -> Task<Self> {
        let text_system = cx.text_system().clone();
        Self::load_names(cx, move || text_system.all_font_names())
    }

    fn load_names(cx: &App, names: impl FnOnce() -> Vec<String> + Send + 'static) -> Task<Self> {
        cx.background_executor()
            .spawn(async move { Self::with_system_faces(names()) })
    }

    #[cfg(not(target_family = "wasm"))]
    fn with_system_faces(names: Vec<String>) -> Self {
        let mut database = fontdb::Database::new();
        database.load_system_fonts();
        let faces = faces_by_family(&database);
        Self::from_names(names, faces)
    }

    #[cfg(target_family = "wasm")]
    fn with_system_faces(names: Vec<String>) -> Self {
        Self::from_names(names, BTreeMap::new())
    }

    /// Builds a catalog from font data. Use this for bundled fonts or a fixed
    /// set of fonts in tests.
    ///
    /// Each item contains the bytes of a TrueType or OpenType font file or
    /// collection. The catalog skips data that is not a font.
    pub fn from_fonts<D: AsRef<[u8]>>(fonts: &[D]) -> Self {
        let mut catalog = Self::default();
        catalog.include_fonts(fonts);
        catalog
    }

    fn from_names(names: Vec<String>, mut faces: BTreeMap<String, Vec<FontFace>>) -> Self {
        let mut families: Vec<FontFamily> = names
            .into_iter()
            .map(|name| FontFamily {
                faces: faces.remove(&name).unwrap_or_default(),
                name: name.into(),
                added: false,
            })
            .collect();
        sort_families(&mut families);
        families.dedup_by(|a, b| a.name == b.name);
        Self {
            families: Arc::new(families),
        }
    }

    /// Reads families from font files supplied by the user and marks them as
    /// added. New faces join any existing faces in the same family.
    ///
    /// Returns the family names and updates only the catalog. To draw with the
    /// fonts, also register the data with `cx.text_system().add_fonts`. Use
    /// [`FontPickerState::add_fonts`](super::FontPickerState::add_fonts) to do
    /// both.
    pub fn add_fonts<D: AsRef<[u8]>>(&mut self, fonts: &[D]) -> Vec<SharedString> {
        self.insert_fonts(fonts, true)
    }

    /// Reads faces from fonts the application registered itself (for example,
    /// bundled fonts). The catalog does not mark these families as user
    /// additions.
    pub fn include_fonts<D: AsRef<[u8]>>(&mut self, fonts: &[D]) -> Vec<SharedString> {
        self.insert_fonts(fonts, false)
    }

    fn insert_fonts<D: AsRef<[u8]>>(&mut self, fonts: &[D], added: bool) -> Vec<SharedString> {
        let mut database = fontdb::Database::new();
        for font in fonts {
            database.load_font_data(font.as_ref().to_vec());
        }
        let found = faces_by_family(&database);
        let names: Vec<SharedString> = found.keys().cloned().map(SharedString::from).collect();

        let families = Arc::make_mut(&mut self.families);
        for (name, faces) in found {
            match families
                .iter_mut()
                .find(|family| family.name.as_ref() == name)
            {
                Some(family) => {
                    for face in faces {
                        if !family.faces.contains(&face) {
                            family.faces.push(face);
                        }
                    }
                    family.added |= added;
                }
                None => families.push(FontFamily {
                    name: name.into(),
                    faces,
                    added,
                }),
            }
        }
        sort_families(families);
        names
    }

    /// Returns all families sorted by name.
    pub fn families(&self) -> &[FontFamily] {
        &self.families
    }

    /// The family named `name`, ignoring case.
    pub fn family(&self, name: &str) -> Option<&FontFamily> {
        self.families
            .iter()
            .find(|family| family.name.eq_ignore_ascii_case(name))
    }

    /// The families whose names contain `query`, ignoring case, and with
    /// `monospace_only` only the monospaced ones.
    pub fn search<'a>(
        &'a self,
        query: &'a str,
        monospace_only: bool,
    ) -> impl Iterator<Item = &'a FontFamily> + 'a {
        let query = query.trim().to_lowercase();
        self.families.iter().filter(move |family| {
            (!monospace_only || family.is_monospace())
                && (query.is_empty() || family.name.to_lowercase().contains(&query))
        })
    }
}

fn sort_families(families: &mut [FontFamily]) {
    families.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// The faces in `database`, by the English name of their family, with each
/// family's faces lightest first and upright before italic.
fn faces_by_family(database: &fontdb::Database) -> BTreeMap<String, Vec<FontFace>> {
    let mut families: BTreeMap<String, Vec<FontFace>> = BTreeMap::new();
    for info in database.faces() {
        let Some((family, _)) = info.families.first() else {
            continue;
        };
        let Some(face) = database
            .with_face_data(info.id, |data, index| FontFace::read(data, index))
            .flatten()
        else {
            continue;
        };
        let faces = families.entry(family.clone()).or_default();
        if !faces.contains(&face) {
            faces.push(face);
        }
    }
    for faces in families.values_mut() {
        faces.sort_by(|a, b| {
            a.italic
                .cmp(&b.italic)
                .then_with(|| a.weight.0.total_cmp(&b.weight.0))
        });
    }
    families
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[gpui::test]
    async fn family_enumeration_waits_for_the_background_executor(cx: &mut gpui::TestAppContext) {
        let enumerated = Arc::new(AtomicBool::new(false));
        let load = cx.update(|cx| {
            FontCatalog::load_names(cx, {
                let enumerated = enumerated.clone();
                move || {
                    enumerated.store(true, Ordering::SeqCst);
                    vec!["A test family".into()]
                }
            })
        });
        assert!(!enumerated.load(Ordering::SeqCst));
        let catalog = load.await;
        assert!(enumerated.load(Ordering::SeqCst));
        assert!(catalog.family("A test family").is_some());
    }
}
