use lopdf::{Document, Object, ObjectId, Stream, StringFormat, dictionary};
use std::{collections::HashMap, fmt::Write};
use ttf_parser::{Face, GlyphId};

pub(super) struct Font {
    face: Face<'static>,
    bold: bool,
    codes: HashMap<char, u16>,
    chars: Vec<char>,
}

impl Font {
    pub(super) fn new(bold: bool) -> Self {
        let bytes: &[u8] = if bold {
            include_bytes!("../../fonts/NotoSans-Bold.ttf")
        } else {
            include_bytes!("../../fonts/NotoSans-Regular.ttf")
        };
        Self {
            face: Face::parse(bytes, 0).expect("bundled Noto Sans"),
            bold,
            codes: HashMap::new(),
            chars: Vec::new(),
        }
    }

    fn glyph(&self, ch: char) -> GlyphId {
        self.face.glyph_index(ch).unwrap_or(GlyphId(0))
    }

    fn advance(&self, glyph: GlyphId) -> u16 {
        self.face.glyph_hor_advance(glyph).unwrap_or_default()
    }

    pub(super) fn width(&self, text: &str, size: f32) -> f32 {
        let units: f32 = text
            .chars()
            .map(|ch| f32::from(self.advance(self.glyph(ch))))
            .sum();
        units * size / f32::from(self.face.units_per_em())
    }

    // Give each character its own CID, even if several share a glyph or use .notdef.
    // CID 0 is reserved. The export limit keeps the alphabet within two bytes.
    pub(super) fn encode(&mut self, text: &str) -> Object {
        let mut bytes = Vec::with_capacity(text.len());
        for ch in text.chars() {
            let cid = self.codes.entry(ch).or_insert_with(|| {
                self.chars.push(ch);
                self.chars.len() as u16
            });
            bytes.extend(cid.to_be_bytes());
        }
        Object::String(bytes, StringFormat::Hexadecimal)
    }

    pub(super) fn embed(self, doc: &mut Document) -> ObjectId {
        let face = &self.face;
        let name = if self.bold {
            "NotoSans-Bold"
        } else {
            "NotoSans-Regular"
        };
        let data = face.raw_face().data;
        let file = doc.add_object(Stream::new(
            dictionary! { "Length1" => data.len() as i64 },
            data.to_vec(),
        ));
        let bounds = face.global_bounding_box();
        let scale = 1000.0 / f32::from(face.units_per_em());
        let metric = |n: i16| Object::from(f32::from(n) * scale);
        let descriptor = doc.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => name, "FontFile2" => file,
            "Flags" => 4, "ItalicAngle" => 0, "StemV" => if self.bold { 140 } else { 80 },
            "FontBBox" => vec![metric(bounds.x_min), metric(bounds.y_min), metric(bounds.x_max), metric(bounds.y_max)],
            "Ascent" => metric(face.ascender()), "Descent" => metric(face.descender()),
            "CapHeight" => metric(face.capital_height().unwrap_or(face.ascender())),
        });
        let mut glyphs = vec![0, 0];
        let mut widths = Vec::new();
        for &ch in &self.chars {
            let glyph = self.glyph(ch);
            glyphs.extend(glyph.0.to_be_bytes());
            widths.push(Object::from(f32::from(self.advance(glyph)) * scale));
        }
        let mapping = doc.add_object(Stream::new(dictionary! {}, glyphs));
        let descendant = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => name,
            "FontDescriptor" => descriptor, "CIDToGIDMap" => mapping,
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"),
                "Ordering" => Object::string_literal("Identity"), "Supplement" => 0,
            },
            "W" => vec![1.into(), Object::Array(widths)],
        });
        let unicode = doc.add_object(Stream::new(dictionary! {}, to_unicode(&self.chars)));
        doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => name,
            "Encoding" => "Identity-H", "DescendantFonts" => vec![descendant.into()],
            "ToUnicode" => unicode,
        })
    }
}

fn to_unicode(chars: &[char]) -> Vec<u8> {
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let mut cid = 1;
    for group in chars.chunks(100) {
        writeln!(cmap, "{} beginbfchar", group.len()).unwrap();
        for ch in group {
            write!(cmap, "<{cid:04X}> <").unwrap();
            for unit in ch.encode_utf16(&mut [0; 2]) {
                write!(cmap, "{unit:04X}").unwrap();
            }
            cmap.push_str(">\n");
            cid += 1;
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    cmap.into_bytes()
}
