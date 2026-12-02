//! Port of `x/net/html` 的 foreign.go（外来内容属性/标签名调整与整合点判定）。

use crate::dom::{Arena, Attribute};

/// Port of `adjustAttributeNames`：按 nameMap 就地改属性键。
pub fn adjust_attribute_names(attrs: &mut [Attribute], name_map: &[(&[u8], &[u8])]) {
    for a in attrs.iter_mut() {
        for (k, v) in name_map {
            if a.key == *k {
                a.key = v.to_vec();
            }
        }
    }
}

/// Port of `adjustForeignAttributes`：xlink:/xml:/xmlns: 前缀属性拆命名空间。
pub fn adjust_foreign_attributes(attrs: &mut [Attribute]) {
    for a in attrs.iter_mut() {
        if a.key.first() != Some(&b'x') {
            continue;
        }
        match a.key.as_slice() {
            b"xlink:actuate" | b"xlink:arcrole" | b"xlink:href" | b"xlink:role" | b"xlink:show"
            | b"xlink:title" | b"xlink:type" | b"xml:base" | b"xml:lang" | b"xml:space"
            | b"xmlns:xlink" => {
                let j = a.key.iter().position(|&c| c == b':').unwrap();
                a.namespace = String::from_utf8_lossy(&a.key[..j]).into_owned();
                a.key = a.key[j + 1..].to_vec();
            }
            _ => {}
        }
    }
}

/// Port of `htmlIntegrationPoint`。
pub fn html_integration_point(arena: &Arena, n: usize) -> bool {
    let node = arena.get(n);
    if node.ntype != crate::dom::ELEMENT_NODE {
        return false;
    }
    match node.namespace.as_str() {
        "math" => {
            if node.data == b"annotation-xml" {
                for a in &node.attrs {
                    if a.key == b"encoding"
                        && (crate::parse::equal_fold_bytes(&a.val, b"text/html")
                            || crate::parse::equal_fold_bytes(&a.val, b"application/xhtml+xml"))
                    {
                        return true;
                    }
                }
            }
            false
        }
        "svg" => matches!(node.data.as_slice(), b"desc" | b"foreignObject" | b"title"),
        _ => false,
    }
}

/// Port of `mathMLTextIntegrationPoint`。
pub fn math_ml_text_integration_point(arena: &Arena, n: usize) -> bool {
    let node = arena.get(n);
    if node.namespace != "math" {
        return false;
    }
    matches!(
        node.data.as_slice(),
        b"mi" | b"mo" | b"mn" | b"ms" | b"mtext"
    )
}

/// foreign.go breakout 表（字节序排序，供二分查找）。
pub const BREAKOUT: &[&[u8]] = &[
    b"b",
    b"big",
    b"blockquote",
    b"body",
    b"br",
    b"center",
    b"code",
    b"dd",
    b"div",
    b"dl",
    b"dt",
    b"em",
    b"embed",
    b"h1",
    b"h2",
    b"h3",
    b"h4",
    b"h5",
    b"h6",
    b"head",
    b"hr",
    b"i",
    b"img",
    b"li",
    b"listing",
    b"menu",
    b"meta",
    b"nobr",
    b"ol",
    b"p",
    b"pre",
    b"ruby",
    b"s",
    b"small",
    b"span",
    b"strong",
    b"strike",
    b"sub",
    b"sup",
    b"table",
    b"tt",
    b"u",
    b"ul",
    b"var",
];

/// foreign.go svgTagNameAdjustments（字节序排序，供二分查找）。
pub const SVG_TAG_NAME_ADJUSTMENTS: &[(&[u8], &[u8])] = &[
    (b"altglyph", b"altGlyph"),
    (b"altglyphdef", b"altGlyphDef"),
    (b"altglyphitem", b"altGlyphItem"),
    (b"animatecolor", b"animateColor"),
    (b"animatemotion", b"animateMotion"),
    (b"animatetransform", b"animateTransform"),
    (b"clippath", b"clipPath"),
    (b"feblend", b"feBlend"),
    (b"fecolormatrix", b"feColorMatrix"),
    (b"fecomponenttransfer", b"feComponentTransfer"),
    (b"fecomposite", b"feComposite"),
    (b"feconvolvematrix", b"feConvolveMatrix"),
    (b"fediffuselighting", b"feDiffuseLighting"),
    (b"fedisplacementmap", b"feDisplacementMap"),
    (b"fedistantlight", b"feDistantLight"),
    (b"feflood", b"feFlood"),
    (b"fefunca", b"feFuncA"),
    (b"fefuncb", b"feFuncB"),
    (b"fefuncg", b"feFuncG"),
    (b"fefuncr", b"feFuncR"),
    (b"fegaussianblur", b"feGaussianBlur"),
    (b"feimage", b"feImage"),
    (b"femerge", b"feMerge"),
    (b"femergenode", b"feMergeNode"),
    (b"femorphology", b"feMorphology"),
    (b"feoffset", b"feOffset"),
    (b"fepointlight", b"fePointLight"),
    (b"fespecularlighting", b"feSpecularLighting"),
    (b"fespotlight", b"feSpotLight"),
    (b"fetile", b"feTile"),
    (b"feturbulence", b"feTurbulence"),
    (b"foreignobject", b"foreignObject"),
    (b"glyphref", b"glyphRef"),
    (b"lineargradient", b"linearGradient"),
    (b"radialgradient", b"radialGradient"),
    (b"textpath", b"textPath"),
];

/// foreign.go mathMLAttributeAdjustments。
pub const MATH_ML_ATTRIBUTE_ADJUSTMENTS: &[(&[u8], &[u8])] =
    &[(b"definitionurl", b"definitionURL")];

/// foreign.go svgAttributeAdjustments（字节序排序，供二分查找）。
pub const SVG_ATTRIBUTE_ADJUSTMENTS: &[(&[u8], &[u8])] = &[
    (b"attributename", b"attributeName"),
    (b"attributetype", b"attributeType"),
    (b"basefrequency", b"baseFrequency"),
    (b"baseprofile", b"baseProfile"),
    (b"calcmode", b"calcMode"),
    (b"clippathunits", b"clipPathUnits"),
    (b"diffuseconstant", b"diffuseConstant"),
    (b"edgemode", b"edgeMode"),
    (b"filterunits", b"filterUnits"),
    (b"glyphref", b"glyphRef"),
    (b"gradienttransform", b"gradientTransform"),
    (b"gradientunits", b"gradientUnits"),
    (b"kernelmatrix", b"kernelMatrix"),
    (b"kernelunitlength", b"kernelUnitLength"),
    (b"keypoints", b"keyPoints"),
    (b"keysplines", b"keySplines"),
    (b"keytimes", b"keyTimes"),
    (b"lengthadjust", b"lengthAdjust"),
    (b"limitingconeangle", b"limitingConeAngle"),
    (b"markerheight", b"markerHeight"),
    (b"markerunits", b"markerUnits"),
    (b"markerwidth", b"markerWidth"),
    (b"maskcontentunits", b"maskContentUnits"),
    (b"maskunits", b"maskUnits"),
    (b"numoctaves", b"numOctaves"),
    (b"pathlength", b"pathLength"),
    (b"patterncontentunits", b"patternContentUnits"),
    (b"patterntransform", b"patternTransform"),
    (b"patternunits", b"patternUnits"),
    (b"pointsatx", b"pointsAtX"),
    (b"pointsaty", b"pointsAtY"),
    (b"pointsatz", b"pointsAtZ"),
    (b"preservealpha", b"preserveAlpha"),
    (b"preserveaspectratio", b"preserveAspectRatio"),
    (b"primitiveunits", b"primitiveUnits"),
    (b"refx", b"refX"),
    (b"refy", b"refY"),
    (b"repeatcount", b"repeatCount"),
    (b"repeatdur", b"repeatDur"),
    (b"requiredextensions", b"requiredExtensions"),
    (b"requiredfeatures", b"requiredFeatures"),
    (b"specularconstant", b"specularConstant"),
    (b"specularexponent", b"specularExponent"),
    (b"spreadmethod", b"spreadMethod"),
    (b"startoffset", b"startOffset"),
    (b"stddeviation", b"stdDeviation"),
    (b"stitchtiles", b"stitchTiles"),
    (b"surfacescale", b"surfaceScale"),
    (b"systemlanguage", b"systemLanguage"),
    (b"tablevalues", b"tableValues"),
    (b"targetx", b"targetX"),
    (b"targety", b"targetY"),
    (b"textlength", b"textLength"),
    (b"viewbox", b"viewBox"),
    (b"viewtarget", b"viewTarget"),
    (b"xchannelselector", b"xChannelSelector"),
    (b"ychannelselector", b"yChannelSelector"),
    (b"zoomandpan", b"zoomAndPan"),
];
