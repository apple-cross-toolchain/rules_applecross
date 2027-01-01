//! Collection view controllers' collection views and their prototype cells
//! (docs/clean-room/ibtool.md, "Collection view controllers").

use super::*;

/// A collection view controller's view nib: its collection view, the root
/// view, with its flow layout and its prototype cells' nibs. Returns the
/// nib's root, whether it uses the controller's placeholder, and the ids of
/// the segues its cells trigger.
#[allow(clippy::too_many_arguments)]
pub(super) fn collection_view_nib(
    settings: Settings, module: Option<&str>, vc_id: &str, cv: Node, f: &Frame,
    vc_outlets: &[(String, String)], gestures: &[String],
) -> Result<(Object, bool, Vec<String>, Vec<String>), String> {
    only_attributes(cv, &[
        ("key", Some("view")), ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")), ("contentMode", Some("scaleToFill")),
        ("dataMode", Some("prototypes")), ("id", None), ("opaque", Some("NO")), ("minimumZoomScale", None), ("maximumZoomScale", None),
    ])?;
    only_children(cv, &["rect", "autoresizingMask", "color", "collectionViewFlowLayout", "collectionViewLayout", "cells", "collectionReusableView", "connections"])?;
    for c in children(cv, "color") {
        if c.attribute("key") != Some("backgroundColor") {
            return fail(format!("a collection view's {} colour is not supported by this ibtool", c.attribute("key").unwrap_or("")));
        }
    }
    let cv_id = attr(cv, "id")?;
    let root_name = view_name(cv_id);

    // The collection view's outlets, to its controller.
    let mut outlets: Vec<(String, &str, String)> = vc_outlets.iter().map(|(l, d)| (l.clone(), "upstream", d.clone())).collect();
    for c in children(cv, "connections") {
        only_children(c, &["outlet", "outletCollection"])?;
        for o in children(c, "outletCollection") {
            only_attributes(o, &[("property", Some("gestureRecognizers")), ("destination", None), ("appends", Some("YES")), ("id", None)])?;
        }
        for o in children(c, "outlet") {
            only_attributes(o, &[("property", None), ("destination", None), ("id", None)])?;
            if attr(o, "destination")? != vc_id {
                return fail("a collection view's outlets to anything but its controller are not supported by this ibtool");
            }
            outlets.push((attr(o, "property")?.to_string(), "collection", "upstream".to_string()));
        }
    }
    for (_, destination) in vc_outlets {
        if *destination != root_name {
            return fail("a collection view controller's outlets into anything but its collection view are not supported by this ibtool");
        }
    }
    let upstream_used = !outlets.is_empty();
    // Its gesture recognizers' placeholders first, numbered from 1, then
    // the controller's (a corpus storyboard).
    if !gestures.is_empty() && !upstream_used {
        return fail("a collection view's gesture recognizers without its outlets to its controller are not supported by this ibtool");
    }

    let (cells, segues) = prototypes(cv)?;

    let mut nib = Nib::new(settings);
    let owner = proxy(&mut nib, "IBFilesOwner", "owner");
    let responder = proxy(&mut nib, "IBFirstResponder", "responder");
    let mut top = vec![owner, responder];
    let mut objects = vec![reference("owner"), reference("responder")];
    for (i, g) in gestures.iter().enumerate() {
        top.push(proxy(&mut nib, &format!("UpstreamPlaceholder-{}", i + 1), &format!("gesture {g}")));
        objects.push(reference(format!("gesture {g}")));
    }
    if upstream_used {
        top.push(proxy(&mut nib, &format!("UpstreamPlaceholder-{}", gestures.len() + 1), "upstream"));
        objects.push(reference("upstream"));
    }
    for i in 0..segues.len() {
        let name = format!("upstream segue {i}");
        top.push(proxy(&mut nib, &format!("UpstreamPlaceholder-{}", gestures.len() + i + 1 + usize::from(upstream_used)), &name));
        objects.push(reference(name));
    }

    // Without a mask, 36, as any view's; an empty one left out.
    let mask = match children(cv, "autoresizingMask").next() {
        Some(m) => autoresizing_mask(m)?,
        None => 36,
    };
    let mask = (mask != 0).then_some(("UIAutoresizingMask", Value::Int(mask)));
    let (values, estimated) = collection_values(&mut nib, module, cv, f, &cells, mask, Vec::new(), "layout")?;
    top.push(Value::New(Object::new("UICollectionView", values).named(root_name.clone())));
    objects.push(reference(root_name.clone()));
    objects.push(reference("layout"));

    // Outlets, `view` among them, in byte order of their names.
    outlets.push(("view".to_string(), "owner", root_name.clone()));
    outlets.sort_by(|a, b| a.0.cmp(&b.0));
    let mut connections = Vec::new();
    if !gestures.is_empty() {
        let destinations = gestures.iter().map(|g| reference(format!("gesture {g}"))).collect();
        connections.push(outlet_collection(&mut nib, "gestureRecognizers", &root_name, destinations, "NSArray", true));
    }
    for (label, source, destination) in &outlets {
        let source = if *source == "collection" { root_name.as_str() } else { source };
        connections.push(outlet(&mut nib, label, source, destination));
    }
    let pairs = if estimated { vec![estimated_item_size(&mut nib, "layout")] } else { Vec::new() };
    let root = root_object_with_pairs(&mut nib, top, objects, connections, pairs);
    Ok((root, upstream_used, segues, std::mem::take(&mut nib.varied)))
}

/// A collection view's prototype cells with their reuse identifiers, in
/// byte order of those, with the placeholder of each one's segue; and the
/// segues' ids. Each prototype is a nib of its own; a cell's segue is a
/// placeholder of the collection view's nib, after the controller's, in
/// document order.
#[allow(clippy::type_complexity)]
fn prototypes<'a, 'i>(cv: Node<'a, 'i>) -> Result<(Vec<(&'a str, Node<'a, 'i>, Option<String>)>, Vec<String>), String> {
    let mut cells: Vec<(&str, Node, Option<String>)> = Vec::new();
    let mut segues = Vec::new();
    for c in children(cv, "cells") {
        only_children(c, &["collectionViewCell"])?;
        for cell in children(c, "collectionViewCell") {
            let reuse = cell.attribute("reuseIdentifier").ok_or("a collection view cell without a reuse identifier is not supported by this ibtool")?;
            if cells.iter().any(|(r, ..)| *r == reuse) {
                return fail(format!("two prototypes reused as {reuse:?} are not supported by this ibtool"));
            }
            let segue = children(cell, "connections").flat_map(|cs| children(cs, "segue")).map(|sg| attr(sg, "id")).next().transpose()?;
            let placeholder = segue.map(|id| {
                segues.push(id.to_string());
                format!("upstream segue {}", segues.len() - 1)
            });
            cells.push((reuse, cell, placeholder));
        }
    }
    cells.sort_by(|a, b| a.0.cmp(b.0));
    Ok((cells, segues))
}

/// The estimated item size an automatic one is set to as the nib loads:
/// the largest size, a key-value pair of the layout (`layout`).
fn estimated_item_size(nib: &mut Nib, layout: &str) -> Value {
    let size = nib.string("{1.7976931348623157e+308, 1.7976931348623157e+308}");
    let value = Value::New(Object::new("NSValue", vec![("NS.special", Value::Int(2)), ("NS.sizeval", size)]));
    let key_path = nib.string("estimatedItemSize");
    Value::New(Object::new("UINibKeyValuePair", vec![("UIObject", reference(layout)), ("UIValue", value), ("UIKeyPath", key_path)]))
}

/// A collection view's values, from its geometry to its prefetching:
/// `mask` its autoresizing mask's key, `layout_keys` (a subview's
/// constraint values) after its clipping, its flow layout named
/// `layout`; and whether that estimates its items' sizes automatically.
#[allow(clippy::too_many_arguments)]
fn collection_values(
    nib: &mut Nib, module: Option<&str>, cv: Node, f: &Frame, cells: &[(&str, Node, Option<String>)],
    mask: Option<(&'static str, Value)>, layout_keys: Vec<(&'static str, Value)>, layout: &str,
) -> Result<(Vec<(&'static str, Value)>, bool), String> {
    let mut values = Vec::new();
    geometry(&mut values, f);
    // An opaque grey white is the system background colour, as a table's
    // is its own (with colorMatched).
    if let Some(c) = child(cv, "color", "backgroundColor") {
        let background = if nib.color_matched && opaque_grey_white(c)? {
            nib.system_color("systemBackgroundColor", &SystemColor::Gray([1.0, 1.0]))?
        } else {
            color(nib, c)?
        };
        values.push(("UIBackgroundColor", background));
    }
    values.push(("UIDeepDrawRect", Value::Bool(true)));
    // Unless it says it isn't opaque (one probe).
    if cv.attribute("opaque").is_none() {
        values.push(("UIOpaque", Value::Bool(true)));
    }
    if cv.attribute("multipleTouchEnabled").is_some() {
        values.push(("UIMultipleTouchEnabled", Value::Bool(true)));
    }
    values.push(("UIAutoresizeSubviews", Value::Bool(true)));
    values.extend(mask);
    if cv.attribute("clipsSubviews").is_some() {
        values.push(("UIClipsToBounds", Value::Bool(true)));
    }
    // A root collection view takes the document's tint.
    if cv.attribute("key") == Some("view") {
        if let Some(tint) = document_tint(cv)? {
            values.push(("UITintColor", color(nib, tint)?));
        }
    }
    values.extend(layout_keys);
    margins(&mut values, cv)?;
    values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
    nib.large_content(&mut values);
    values.push(("UIScrollViewIndicatorInsetAdjustmentBehavior", Value::Int(1)));
    // Hidden indicators, paging, then after `UIBouncesZoom` a vertical
    // bounce (four probes).
    for (attribute, key) in [("showsHorizontalScrollIndicator", "UIShowsHorizontalScrollIndicator"), ("showsVerticalScrollIndicator", "UIShowsVerticalScrollIndicator")] {
        if cv.attribute(attribute).is_some() {
            values.push((key, Value::Bool(false)));
        }
    }
    if cv.attribute("pagingEnabled").is_some() {
        values.push(("UIPagingEnabled", Value::Bool(true)));
    }
    values.push(("UIBouncesZoom", Value::Bool(true)));
    if cv.attribute("alwaysBounceVertical").is_some() {
        values.push(("UIAlwaysBounceVertical", Value::Bool(true)));
    }
    // Zoom scales when given, as a scroll view's (two probes).
    for (a, key) in [("minimumZoomScale", "UIMinimumZoomScale"), ("maximumZoomScale", "UIMaximumZoomScale")] {
        if let Some(z) = cv.attribute(a) {
            values.push((key, Value::Float(number(z)? as f32)));
        }
    }
    // A collection view without data (`dataMode="none"`) leaves its nil
    // delegate out (one probe).
    if cv.attribute("dataMode") != Some("none") {
        values.push(("UIDelegate", Value::Nil));
    }
    values.push(("UIScrollViewContentInsetAdjustmentBehavior", Value::Int(0)));
    let (flow, estimated) = match child(cv, "collectionViewLayout", "collectionViewLayout") {
        Some(custom) => (custom_layout(nib, module, custom)?, false),
        None => flow_layout(nib, module, cv)?,
    };
    values.push(("UICollectionLayout", Value::New(flow.named(layout))));
    values.push(("UIAllowsUserInitiatedMultipleSelection", Value::Bool(true)));
    if !cells.is_empty() {
        // A cell's external objects: its own nib's placeholder for its
        // segue's.
        let mut external = Vec::new();
        for (reuse, _, placeholder) in cells {
            external.push(nib.string(reuse));
            let objects = match placeholder {
                Some(p) => vec![nib.string("UpstreamPlaceholder-1"), reference(p.clone())],
                None => Vec::new(),
            };
            external.push(nib.array("NSMutableDictionary", objects));
        }
        values.push(("UICollectionViewCellPrototypeNibExternalObjects", nib.array("NSMutableDictionary", external)));
    }
    // Section headers and footers: by kind and reuse identifier, an empty
    // table of external objects after the cells' and a nib after theirs
    // (three probes).
    let mut supplementary = Vec::new();
    for v in children(cv, "collectionReusableView") {
        let kind = match v.attribute("key") {
            Some("sectionHeaderView") => "UICollectionElementKindSectionHeader",
            Some("sectionFooterView") => "UICollectionElementKindSectionFooter",
            _ => return fail("a collection reusable view other than a section header or footer is not supported by this ibtool"),
        };
        supplementary.push((format!("{kind}/{}", attr(v, "reuseIdentifier")?), v));
    }
    // In byte order of their keys (one probe of a header and a footer).
    supplementary.sort_by(|a, b| a.0.cmp(&b.0));
    if !supplementary.is_empty() {
        let mut external = Vec::new();
        for (key, _) in &supplementary {
            external.push(nib.string(key));
            external.push(nib.array("NSMutableDictionary", Vec::new()));
        }
        values.push(("UICollectionViewSupplementaryViewPrototypeNibExternalObjects", nib.array("NSMutableDictionary", external)));
    }
    if !cells.is_empty() {
        let mut nibs = Vec::new();
        for (reuse, c, placeholder) in cells {
            let (bytes, mut varied) = cell_nib_varied(nib.settings(), module, *c, placeholder.is_some(), None)?;
            nib.varied.append(&mut varied);
            nibs.push(nib.string(reuse));
            let data = Value::New(Object::new("NSData", vec![("NS.bytes", Value::Data(bytes))]));
            nibs.push(Value::New(Object::new("UINib", vec![("captureEnclosingNIBBundleOnDecode", Value::Bool(true)), ("archiveData", data)])));
        }
        values.push(("UICollectionViewCellNibDict", nib.array("NSMutableDictionary", nibs)));
    }
    if !supplementary.is_empty() {
        let mut nibs = Vec::new();
        for (key, v) in &supplementary {
            let (bytes, mut varied) = reusable_view_nib(nib.settings(), module, *v)?;
            nib.varied.append(&mut varied);
            nibs.push(nib.string(key));
            let data = Value::New(Object::new("NSData", vec![("NS.bytes", Value::Data(bytes))]));
            nibs.push(Value::New(Object::new("UINib", vec![("captureEnclosingNIBBundleOnDecode", Value::Bool(true)), ("archiveData", data)])));
        }
        values.push(("UICollectionViewSupplementaryViewNibDict", nib.array("NSMutableDictionary", nibs)));
    }
    // Prefetching, which tvOS leaves off (three probes and a corpus
    // storyboard).
    values.push(("UICollectionViewPrefetchingEnabled", Value::Bool(nib.platform != Platform::Tvos)));
    Ok((values, estimated))
}

/// A collection view as a subview of a controller's view: its cells' nibs
/// inside it as in a collection view controller's, its outlets to the
/// controller, its flow layout listed as its child. Its cells' segues are
/// not supported.
pub(super) fn subview_collection(nib: &mut Nib, scene: &mut Scene, n: Node, name: &str, f: &Frame) -> Result<Object, String> {
    only_attributes(n, &[
        ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")), ("contentMode", Some("scaleToFill")), ("dataMode", None),
        ("opaque", Some("NO")), ("pagingEnabled", Some("YES")), ("minimumZoomScale", None), ("maximumZoomScale", None),
        ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("alwaysBounceVertical", Some("YES")), ("showsHorizontalScrollIndicator", Some("NO")),
        ("showsVerticalScrollIndicator", Some("NO")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
        ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("layoutMarginsFollowReadableWidth", Some("YES")), ("preservesSuperviewLayoutMargins", Some("YES")),
    ])?;
    only_children(n, &["rect", "autoresizingMask", "color", "collectionViewFlowLayout", "collectionViewLayout", "cells", "collectionReusableView", "connections", "constraints"])?;
    for c in children(n, "color") {
        if c.attribute("key") != Some("backgroundColor") {
            return fail(format!("a collection view's {} colour is not supported by this ibtool", c.attribute("key").unwrap_or("")));
        }
    }
    if !matches!(n.attribute("dataMode"), None | Some("prototypes" | "none")) {
        return fail("a collection view's dataMode other than prototypes or none is not supported by this ibtool");
    }
    let (cells, segues) = prototypes(n)?;
    if !segues.is_empty() {
        return fail("segues from the cells of a collection view in a view are not supported by this ibtool");
    }
    for c in children(n, "connections") {
        only_children(c, &["outlet"])?;
        for o in children(c, "outlet") {
            only_attributes(o, &[("property", None), ("destination", None), ("id", None)])?;
            // Or a custom object of the scene (a corpus storyboard).
            let destination = attr(o, "destination")?;
            let to = if custom_object(n, destination) {
                view_name(destination)
            } else if destination == scene.vc_id {
                "upstream".into()
            } else {
                return fail("a collection view's outlets to anything but its controller or a custom object are not supported by this ibtool");
            };
            scene.control_outlets.push((attr(o, "property")?.to_string(), name.to_string(), to));
        }
    }
    let mut layout = Vec::new();
    if does_not_translate(scene, n) {
        layout.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
    }
    if let Some(own) = own_constraints(nib, scene, n, name)? {
        layout.push(("UIViewAutolayoutConstraints", own));
    }
    let layout_name = format!("{name} layout");
    let mask = mask_key(nib, scene, n)?;
    let (mut values, estimated) = collection_values(nib, scene.module, n, f, &cells, mask, layout, &layout_name)?;
    // The objects list its layout as its child.
    scene.subviews.push((Some(name.to_string()), layout_name.clone()));
    if estimated {
        let pair = estimated_item_size(nib, &layout_name);
        scene.pairs.push((layout_name, pair));
    }
    // A custom class swaps in for it, last (one probe).
    if n.attribute("customClass").is_some() {
        let class = runtime_class_name(n, scene.module, "UICollectionView")?;
        values.push(("UIClassName", nib.string(&class)));
        values.push(("UIOriginalClassName", nib.string("UICollectionView")));
        return Ok(Object::new("UIClassSwapper", values));
    }
    Ok(Object::new("UICollectionView", values))
}

/// The collection view's flow layout, and whether it estimates its items'
/// sizes automatically.
fn flow_layout(nib: &mut Nib, module: Option<&str>, cv: Node) -> Result<(Object, bool), String> {
    let layout = child(cv, "collectionViewFlowLayout", "collectionViewLayout").ok_or("a collection view without a flow layout is not supported by this ibtool")?;
    only_attributes(layout, &[
        ("key", Some("collectionViewLayout")), ("automaticEstimatedItemSize", Some("YES")), ("minimumLineSpacing", None),
        ("minimumInteritemSpacing", None), ("scrollDirection", Some("horizontal")), ("customClass", None), ("customModule", None),
        ("customModuleProvider", None), ("id", None),
    ])?;
    only_children(layout, &["size", "inset"])?;
    let mut item = None;
    let (mut header, mut footer) = (None, None);
    for s in children(layout, "size") {
        let (w, h) = (number(attr(s, "width")?)?, number(attr(s, "height")?)?);
        match s.attribute("key") {
            Some("itemSize") => item = Some((w, h)),
            Some("headerReferenceSize" | "footerReferenceSize") if (w, h) == (0.0, 0.0) => {}
            Some("headerReferenceSize") => header = Some((w, h)),
            Some("footerReferenceSize") => footer = Some((w, h)),
            _ => return fail("a flow layout's sizes other than its item size are not supported by this ibtool"),
        }
    }
    // Its section inset, top, left, bottom and right, unless zero (one
    // probe).
    let mut section_inset = None;
    for i in children(layout, "inset") {
        if i.attribute("key") != Some("sectionInset") {
            return fail("a flow layout's insets other than its section inset are not supported by this ibtool");
        }
        let edge = |k: &str| number(attr(i, k)?);
        let inset = [edge("minY")?, edge("minX")?, edge("maxY")?, edge("maxX")?];
        if inset != [0.0; 4] {
            section_inset = Some(inset);
        }
    }
    let mut values = Vec::new();
    // Spacings of 10 are the default, left out; others are floats, a
    // missing one 0. tvOS leaves out a line spacing of 100 only (70 probes).
    let tv = nib.platform == Platform::Tvos;
    let spacing = |key: &str| -> Result<f64, String> { layout.attribute(key).map_or(Ok(0.0), number) };
    let interitem = spacing("minimumInteritemSpacing")?;
    if tv || interitem != 10.0 {
        values.push(("UIInteritemSpacing", Value::Float(interitem as f32)));
    }
    let line = spacing("minimumLineSpacing")?;
    if line != if tv { 100.0 } else { 10.0 } {
        values.push(("UILineSpacing", Value::Float(line as f32)));
    }
    // An item size of 50x50 is the default, left out.
    let (w, h) = item.ok_or("a flow layout without an item size is not supported by this ibtool")?;
    if tv || (w, h) != (50.0, 50.0) {
        values.push(("UIItemSize", doubles(&[w, h])));
    }
    // Its header and footer reference sizes, unless zero, after its item
    // size (two probes); beside a section inset or a horizontal scroll
    // direction they aren't established.
    if (header.is_some() || footer.is_some()) && (section_inset.is_some() || layout.attribute("scrollDirection").is_some()) {
        return fail("a flow layout's header or footer size beside a section inset or horizontal scrolling is not supported by this ibtool");
    }
    for (size, key) in [(header, "UIHeaderReferenceSize"), (footer, "UIFooterReferenceSize")] {
        if let Some((w, h)) = size {
            values.push((key, doubles(&[w, h])));
        }
    }
    if let Some(inset) = section_inset {
        values.push(("UISectionInset", doubles(&inset)));
    }
    // A horizontal scroll direction after the item size and section inset
    // (three probes).
    if layout.attribute("scrollDirection").is_some() {
        values.push(("UIScrollDirection", Value::Int(1)));
    }
    let estimated = layout.attribute("automaticEstimatedItemSize").is_some();
    // A custom class is swapped in after its values (one probe).
    if layout.attribute("customClass").is_some() {
        let class = runtime_class_name(layout, module, "UICollectionViewFlowLayout")?;
        values.push(("UIClassName", nib.string(&class)));
        values.push(("UIOriginalClassName", nib.string("UICollectionViewFlowLayout")));
        return Ok((Object::new("UIClassSwapper", values), estimated));
    }
    Ok((Object::new("UICollectionViewFlowLayout", values), estimated))
}

/// A custom layout: its class swapped in for `UICollectionViewLayout`, with
/// nothing else (three probes).
fn custom_layout(nib: &mut Nib, module: Option<&str>, layout: Node) -> Result<Object, String> {
    only_attributes(layout, &[("key", Some("collectionViewLayout")), ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("id", None)])?;
    only_children(layout, &[])?;
    let class = runtime_class_name(layout, module, "UICollectionViewLayout")?;
    let class_name = nib.string(&class);
    let original = nib.string("UICollectionViewLayout");
    Ok(Object::new("UIClassSwapper", vec![("UIClassName", class_name), ("UIOriginalClassName", original)]))
}

/// A xib's collection view cell: its safe-area guide's id, if it has one,
/// and whether it deploys before iOS 17 (unknown without a target).
#[derive(Clone, Copy)]
pub(super) struct XibCell<'a> {
    pub safe_area: Option<&'a str>,
    pub before_17: Option<bool>,
}

/// A prototype cell's nib: the cell, its content view and the content
/// view's subviews.
/// A xib's cell keeps its colours exact and lists its guide after its
/// content view.
pub(super) fn cell_nib(settings: Settings, module: Option<&str>, cell: Node, has_segue: bool, xib: Option<XibCell>) -> Result<Vec<u8>, String> {
    Ok(cell_nib_varied(settings, module, cell, has_segue, xib)?.0)
}

/// `cell_nib`, with the ids of the views whose variations it compiled.
fn cell_nib_varied(settings: Settings, module: Option<&str>, cell: Node, has_segue: bool, xib: Option<XibCell>) -> Result<(Vec<u8>, Vec<String>), String> {
    only_attributes(cell, &[
        ("opaque", Some("NO")), ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")), ("contentMode", Some("center")),
        ("insetsLayoutMarginsFromSafeArea", Some("NO")),
        ("reuseIdentifier", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("id", None),
        ("restorationIdentifier", None),
        // Interface Builder's alone, as a view's (one of the corpus's).
        ("fixedFrame", Some("YES")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")),
    ])?;
    only_children(cell, &["rect", "autoresizingMask", "collectionViewCellContentView", "view", "size", "color", "connections", "constraints", "userDefinedRuntimeAttributes", "edgeInsets"])?;
    if let Some(c) = children(cell, "color").find(|c| c.attribute("key") != Some("backgroundColor")) {
        return fail(format!("a collection view cell's {} colour is not supported by this ibtool", c.attribute("key").unwrap_or("unkeyed")));
    }
    // A custom size is Interface Builder's alone (one probe).
    for size in children(cell, "size") {
        if size.attribute("key") != Some("customSize") {
            return fail(format!("a collection view cell's {} size is not supported by this ibtool", size.attribute("key").unwrap_or("unkeyed")));
        }
    }
    for required in ["opaque", "multipleTouchEnabled", "contentMode"] {
        if cell.attribute(required).is_none() {
            return fail(format!("a collection view cell without {required} is not supported by this ibtool"));
        }
    }
    let cell_name = view_name(attr(cell, "id")?);
    let content = cell
        .children()
        .find(|c| matches!(c.tag_name().name(), "collectionViewCellContentView" | "view") && c.attribute("key") == Some("contentView"))
        .ok_or("a collection view cell without a content view")?;
    only_attributes(content, &[
        ("key", Some("contentView")), ("opaque", Some("NO")), ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")),
        ("contentMode", Some("center")), ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("id", None),
    ])?;
    for required in ["opaque", "multipleTouchEnabled", "contentMode"] {
        if content.attribute(required).is_none() {
            return fail(format!("a cell's content view without {required} is not supported by this ibtool"));
        }
    }
    // The old format's content view may have a background colour, which
    // Xcode leaves out with the view (three probes).
    if content.has_tag_name("view") {
        only_children(content, &["rect", "autoresizingMask", "subviews", "constraints", "color"])?;
        if children(content, "color").any(|c| c.attribute("key") != Some("backgroundColor")) {
            return fail("an old-format content view's colours other than its background are not supported by this ibtool");
        }
    } else {
        only_children(content, &["rect", "autoresizingMask", "subviews", "constraints"])?;
    }
    // Its mask, when it has one, after `UIAutoresizeSubviews` (two probes).
    let mut mask = 0;
    for m in children(content, "autoresizingMask") {
        mask = autoresizing_mask(m)?;
        if m.has_children() {
            return fail("a cell's content view with an autoresizing mask is not supported by this ibtool");
        }
    }
    // The old format's content view (a `<view>` without an id) is not the
    // document's: Xcode makes a plain one, which the objects leave out. The
    // constraints the cell holds are that view's, as is the cell's id in
    // them, and pin it to the cell (four probes).
    let old = content.has_tag_name("view");
    if old && content.attribute("id").is_some() {
        return fail("a collection view cell's old-format content view with an id is not supported by this ibtool");
    }
    let held = children(cell, "constraints").any(|c| c.has_children());
    // Xcode archives the content view's guide all the same (one probe).
    if old && !held && xib.is_some_and(|x| x.safe_area.is_some()) && children(content, "subviews").any(|s| s.has_children()) {
        return fail("an old-format collection view cell with a safe-area guide and subviews but no constraints of its own is not supported by this ibtool");
    }
    if held && !old {
        return fail("constraints held by a collection view cell are not supported by this ibtool");
    }
    let content_name = match content.attribute("id") {
        Some(id) => view_name(id),
        None => format!("{cell_name} content"),
    };

    let mut nib = Nib::new(settings);
    nib.xib = xib.is_some();
    // Its views' size class variations, as a table view cell's (a corpus
    // storyboard's old-format cell, 30 random xibs).
    nib.variations = Some(Vec::new());
    let owner = proxy(&mut nib, "IBFilesOwner", "owner");
    let responder = proxy(&mut nib, "IBFirstResponder", "responder");
    // A cell's segue is its placeholder's.
    let upstream = if has_segue { Some(proxy(&mut nib, "UpstreamPlaceholder-1", "upstream")) } else { None };

    // The content view and its subviews, compiled as a container's are.
    // Its controls' actions may target the cell, as the scene's do its
    // controller.
    let cell_id = attr(cell, "id")?;
    let mut scene = Scene::new(cell_id, module, if old { cell } else { content }, Some(content_name.clone()));
    // A content view holding constraints is pinned to its cell's edges by
    // constraints Xcode makes, which the objects leave out.
    // A xib's is pinned whatever it holds from iOS 17 (five probes); below,
    // as a prototype's (six corpus xibs at iOS 12 and 16, the 22 with
    // constraints alike).
    let constrained = held || children(content, "constraints").any(|c| c.has_children());
    // Not in a versioned bundle's runtime nib, from before iOS 12.3
    // (`runtime_nibs`).
    let pinned = match xib {
        _ if nib.runtime == Some(super::Bundle::Ios12_3) => false,
        None => constrained,
        Some(_) if constrained => true,
        Some(XibCell { before_17: Some(before_17), .. }) => !before_17,
        Some(_) => return fail("a xib's collection view cell without constraints needs --minimum-deployment-target for this ibtool"),
    };
    let cf = frame(content)?;
    let mut cv = Vec::new();
    geometry(&mut cv, &cf);
    let mut subviews = Vec::new();
    // Those its default variation leaves out (the cell's mask in the old
    // format) aren't among its subviews: encoded where something first
    // refers to them, as a root view's.
    let left_out = default_excluded_subviews(if old { cell } else { content })?;
    // Their constraints' order is established for one constraint each with
    // the cell, as a root view's (`compile_document`); with more, or between
    // such a subview and another, it isn't, and is refused (a corpus
    // storyboard's old-format cell, the same in Xcode's repeated compiles).
    if !left_out.is_empty() {
        let holder = if old { cell } else { content };
        let holder_id = holder.attribute("id");
        let mut per_view: HashMap<&str, usize> = HashMap::new();
        for c in children(holder, "constraints").flat_map(|cs| children(cs, "constraint")) {
            let first = c.attribute("firstItem").or(holder_id);
            let second = c.attribute("secondItem");
            let items: Vec<&str> = first.into_iter().chain(second).filter(|i| left_out.contains(i)).collect();
            if items.len() > 1 || (items.len() == 1 && first != holder_id && second.is_some_and(|s| Some(s) != holder_id)) {
                return fail("a constraint between a subview a cell's default variation leaves out and another subview is not supported by this ibtool");
            }
            for i in items {
                *per_view.entry(i).or_default() += 1;
            }
        }
        if per_view.values().any(|n| *n > 1) {
            return fail("several constraints on a subview a cell's default variation leaves out are not supported by this ibtool");
        }
    }
    let mut deferred = Vec::new();
    for s in children(content, "subviews") {
        for c in s.children().filter(|c| c.is_element()) {
            let v = subview(&mut nib, &mut scene, c)?;
            if c.attribute("id").is_some_and(|id| left_out.contains(&id)) {
                deferred.push((crate::nib::DEFERRED, v));
            } else {
                subviews.push(v);
            }
        }
    }
    // A subview's own safe-area guide is a placeholder first in its turn
    // among the objects, as in a view's nib (two corpus xibs); a scroll
    // view's guides aren't established here.
    if !scene.scroll_guides.is_empty() {
        return fail("a safe-area or scroll view guide in a cell, header or table is not supported by this ibtool");
    }
    if scene.actions.iter().any(|a| a.3 != "upstream") || scene.actions.len() > 1 || !scene.segues.is_empty() || !scene.control_outlets.is_empty() {
        return fail("actions other than one on the cell, outlets and segues in a cell are not supported by this ibtool");
    }
    // A cell's nib holds its views' runtime attributes as key-value pairs,
    // as a table cell's (see below), and their accessibility
    // configurations, in the order a controller's view has them.
    if !subviews.is_empty() {
        cv.push(("UISubviews", nib.array("NSMutableArray", subviews)));
    }
    cv.extend(deferred);
    cv.push(("UIDeepDrawRect", Value::Bool(true)));
    if old {
        cv.push(("UIOpaque", Value::Bool(true)));
        cv.push(("UIAutoresizeSubviews", Value::Bool(true)));
        // Without a mask in the document, Interface Builder's default one,
        // flexible right and bottom margins (four corpus xibs); with one,
        // that (two probes).
        match children(content, "autoresizingMask").next() {
            None => cv.push(("UIAutoresizingMask", Value::Int(36))),
            Some(_) if mask != 0 => cv.push(("UIAutoresizingMask", Value::Int(mask))),
            Some(_) => {}
        }
        if pinned {
            cv.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
        }
        // The cell's safe-area guide in its constraints is its content
        // view's, as a subview's own is (a corpus xib).
        if let Some(g) = xib.and_then(|x| x.safe_area).filter(|_| held) {
            scene.safe_areas.push((g.to_string(), content_name.clone()));
        }
        if let Some(own) = held_constraints(&mut nib, &mut scene, cell, content, &content_name, &cell_name)? {
            cv.push(("UIViewAutolayoutConstraints", own));
        }
        // A xib's cell with a safe-area guide and constraints of its own
        // archives its content view's guide (four probes), defined where a
        // constraint first uses it.
        if xib.is_some_and(|x| x.safe_area.is_some()) && held {
            let guide = match scene.layout_guides.iter().find(|g| g.0 == content_name) {
                Some(_) => reference(format!("{content_name} safe area guide")),
                None => super::named_safe_area_guide(&mut nib, &content_name, &format!("{content_name} safe area guide")),
            };
            cv.push(("UIViewLayoutGuides", nib.array("NSMutableArray", vec![guide])));
        }
    } else {
        cv.push(("UIMultipleTouchEnabled", Value::Bool(true)));
        cv.push(("UIAutoresizeSubviews", Value::Bool(true)));
        if mask != 0 {
            cv.push(("UIAutoresizingMask", Value::Int(mask)));
        }
        cv.push(("UIContentMode", Value::Int(4)));
        if content.attribute("clipsSubviews").is_some() {
            cv.push(("UIClipsToBounds", Value::Bool(true)));
        }
        if pinned {
            cv.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
        }
        if let Some(own) = own_constraints(&mut nib, &mut scene, content, &content_name)? {
            cv.push(("UIViewAutolayoutConstraints", own));
        }
        if content.attribute("insetsLayoutMarginsFromSafeArea").is_some() {
            cv.push(("UIViewInsetsLayoutMarginsFromSafeArea", Value::Int(0)));
        }
    }
    cv.push(("UIViewSemanticContentAttribute", Value::Int(0)));
    nib.large_content(&mut cv);
    let content_view = Value::New(Object::new("UIView", cv).named(content_name.clone()));

    let f = frame(cell)?;
    let mut values = Vec::new();
    geometry(&mut values, &f);
    values.push(("UISubviews", nib.array("NSMutableArray", vec![content_view])));
    // Its background colour after its subviews (two probes).
    if let Some(c) = child(cell, "color", "backgroundColor") {
        values.push(("UIBackgroundColor", color(&mut nib, c)?));
    }
    values.push(("UIDeepDrawRect", Value::Bool(true)));
    values.push(("UIMultipleTouchEnabled", Value::Bool(true)));
    values.push(("UIAutoresizeSubviews", Value::Bool(true)));
    // Its mask, left out when empty (one corpus storyboard).
    let mask = match children(cell, "autoresizingMask").next() {
        Some(m) => autoresizing_mask(m)?,
        None => 0,
    };
    if mask != 0 {
        values.push(("UIAutoresizingMask", Value::Int(mask)));
    }
    values.push(("UIContentMode", Value::Int(4)));
    if cell.attribute("clipsSubviews").is_some() {
        values.push(("UIClipsToBounds", Value::Bool(true)));
    }
    // Not translating its mask, after clipping (one of the corpus's).
    if cell.attribute("translatesAutoresizingMaskIntoConstraints").is_some() {
        values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
    }
    if pinned {
        // Leading, trailing, top and bottom.
        let identifier = nib.string("UIIBSystemGenerated");
        let mut pins = vec![Value::New(edge(&cell_name, &content_name, 5, identifier))];
        for attribute in [6, 3, 4] {
            let identifier = nib.string("UIIBSystemGenerated");
            pins.push(Value::New(edge(&cell_name, &content_name, attribute, identifier)));
        }
        values.push(("UIViewAutolayoutConstraints", nib.array("NSMutableArray", pins)));
    }
    // Its layout margins, then not insetting them from the safe area,
    // after the constraints, as a view's (two probes).
    margins(&mut values, cell)?;
    // Its restoration identifier just before its semantic content (one
    // probe).
    restoration_identifier(&mut nib, &mut values, cell);
    values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
    nib.large_content(&mut values);
    // A xib's cell may have none (one probe); a prototype always has one.
    match (cell.attribute("reuseIdentifier"), xib) {
        (Some(reuse), _) => values.push(("UIReuseIdentifier", nib.string(reuse))),
        (None, Some(_)) => {}
        (None, None) => return fail("a prototype cell without a reuse identifier is not supported by this ibtool"),
    }
    values.push(("UISystemBackgroundView", Value::Nil));
    values.push(("UIContentConfigurationView", Value::Nil));
    values.push(("UIContentView", reference(content_name.clone())));
    let object = if cell.attribute("customClass").is_some() {
        let class = runtime_class_name(cell, module, "UICollectionViewCell")?;
        values.push(("UIClassName", nib.string(&class)));
        values.push(("UIOriginalClassName", nib.string("UICollectionViewCell")));
        Object::new("UIClassSwapper", values)
    } else {
        Object::new("UICollectionViewCell", values)
    };
    let mut top = vec![owner, responder];
    top.extend(upstream);
    top.push(Value::New(object.named(cell_name.clone())));

    // The objects: the cell and its content view; then, breadth first, each
    // view's constraints and its subviews.
    let mut objects = vec![reference("owner"), reference("responder")];
    if has_segue {
        objects.push(reference("upstream"));
    }
    objects.push(reference(cell_name.clone()));
    if nib.xib && super::responder_last(cell) {
        super::move_responder(&mut top, &mut objects, &cell_name);
    }
    if !old {
        objects.push(reference(content_name.clone()));
    }
    if xib.is_some_and(|x| x.safe_area.is_some()) {
        objects.push(super::table::cell_safe_area(&mut nib));
    }
    // The old format's content view lists its subviews before its
    // constraints (two probes).
    let mut lifted: Vec<&super::Pulled> = Vec::new();
    let is_listed = |objects: &[Value], s: &String| objects.iter().any(|o| matches!(o, Value::Ref(r) if r == s));
    let mut queue: std::collections::VecDeque<(&String, bool)> = [(&content_name, false)].into();
    while let Some((v, held)) = queue.pop_front() {
        // The deeper views its constraints name, as in a view's nib.
        if held {
            for p in super::pulled_by(&scene.held_pulled, v) {
                let s = &p.view;
                if !is_listed(&objects, s) {
                    lifted.push(p);
                    objects.push(reference(s.clone()));
                    queue.push_back((s, false));
                }
            }
            continue;
        }
        let constraints = || scene.own_constraints.iter().filter(|c| &c.0 == v).map(|c| reference(c.1.clone()));
        let subviews_first = old && v == &content_name;
        for _ in scene.unused_guides.iter().filter(|g| *g == v) {
            objects.push(super::table::cell_safe_area(&mut nib));
        }
        if !subviews_first {
            objects.extend(constraints());
        }
        if scene.held_pulled.iter().any(|p| &p.holder == v) {
            if subviews_first {
                return fail("an old-format collection view cell's constraints on views deeper than its subviews are not supported by this ibtool");
            }
            queue.push_back((v, true));
        }
        for (_, s) in scene.subviews.iter().filter(|s| s.0.as_ref() == Some(v)) {
            if !is_listed(&objects, s) {
                objects.push(reference(s.clone()));
                queue.push_back((s, false));
            }
        }
        if subviews_first {
            objects.extend(constraints());
        }
    }

    // The cell's outlets into its content and to its segue's placeholder,
    // in byte order of their names.
    let mut outlets = Vec::new();
    if has_segue {
        outlets.push(("selectionSegueTemplate", "upstream".to_string()));
    }
    for c in children(cell, "connections") {
        only_children(c, &["outlet", "segue"])?;
        if children(c, "segue").count() > 1 {
            return fail("a cell with more than one segue is not supported by this ibtool");
        }
        for o in children(c, "outlet") {
            only_attributes(o, &[("property", None), ("destination", None), ("id", None)])?;
            // One to a constraint of its views as to a view, as a table
            // view cell's (two corpus xibs).
            let id = attr(o, "destination")?;
            let destination = match cell.descendants().find(|d| d.has_tag_name("constraint") && d.attribute("id") == Some(id)) {
                Some(c) => constraint_name(c)?,
                None => view_name(id),
            };
            if !scene.subviews.iter().any(|s| s.1 == destination) && !scene.own_constraints.iter().any(|c| c.1 == destination) {
                return fail("a cell's outlets to anything but its content's views and their constraints are not supported by this ibtool");
            }
            outlets.push((attr(o, "property")?, destination));
        }
    }
    // Its views' outlets to one another among the cell's, by name, the
    // cell's first where names are equal (two corpus xibs).
    let mut all: Vec<(&str, String, String)> = outlets.iter().map(|(l, d)| (*l, cell_name.clone(), d.clone())).collect();
    if !scene.view_collections.is_empty() {
        return fail("views' outlet collections here are not supported by this ibtool");
    }
    for (label, source, destination) in &scene.view_outlets {
        if !scene.subviews.iter().any(|s| &s.1 == destination) || !scene.subviews.iter().any(|s| &s.1 == source) {
            return fail("a cell's views' outlets to anything but its content's views are not supported by this ibtool");
        }
        all.push((label.as_str(), source.clone(), destination.clone()));
    }
    all.sort_by(|a, b| a.0.cmp(b.0).then((a.1 != cell_name).cmp(&(b.1 != cell_name))));
    let mut connections: Vec<Value> = all.iter().map(|(label, source, destination)| outlet(&mut nib, label, source, destination)).collect();
    // A control's action on the cell after its outlets (one probe).
    for (selector, source, mask, _) in &scene.actions {
        let label = nib.string(selector);
        connections.push(Value::New(Object::new("UIRuntimeEventConnection", vec![
            ("UILabel", label),
            ("UISource", reference(source.clone())),
            ("UIDestination", reference(cell_name.clone())),
            ("UIEventMask", Value::Int(*mask)),
        ])));
    }
    // The cell's own runtime attributes, as its views' are.
    let own = super::runtime_attributes(&mut nib, cell, &cell_name)?;
    scene.pairs.extend(own.into_iter().map(|p| (cell_name.clone(), p)));
    // Pairs of several views by their places, as decimal strings.
    let listed = |name: &String| objects.iter().position(|o| matches!(o, Value::Ref(r) if r == name)).map(|i| (i + 1).to_string());
    if scene.pairs.iter().any(|p| listed(&p.0).is_none()) {
        return fail("key-value pairs of a view a cell's objects don't list are not supported by this ibtool");
    }
    scene.pairs.sort_by_key(|p| listed(&p.0));
    let pairs = std::mem::take(&mut scene.pairs).into_iter().map(|p| p.1).collect();
    // Its excluded constraints where the objects list them, and its trait
    // storage list, the cell its top-level object, as a table view cell's
    // (`table::cell_nib`).
    let holder = |name: &String| scene.own_constraints.iter().find(|c| &c.1 == name).map(|c| c.0.clone());
    let keys = super::variation_keys(&nib, &objects, &lifted, holder);
    let mut objects = objects;
    for o in std::mem::take(&mut nib.withheld) {
        let name = o.name.clone().expect("named");
        let at = objects.iter().position(|v| matches!(v, Value::Ref(r) if *r == name)).ok_or("an excluded constraint a cell's objects don't list is not supported by this ibtool")?;
        objects[at] = Value::New(o);
    }
    let mut order = vec![cell_name.clone(), content_name.clone()];
    if let Some(content) = cell.children().find(|c| c.attribute("key") == Some("contentView")) {
        let own = usize::from(content.attribute("id").is_some());
        order.extend(super::storage_walk(&keys, content, &mut Default::default()).into_iter().skip(own).map(view_name));
    }
    let traits = super::trait_storage_list(&mut nib, &cell_name, &order, &keys, &[], if old { std::slice::from_ref(&content_name) } else { &[] })?;
    let visit = match cell.children().find(|c| c.attribute("key") == Some("contentView")) {
        Some(content) => super::cell_visit(content, nib.xib, &scene)?,
        None => Vec::new(),
    };
    scene.accessibility.sort_by_key(|a| visit.iter().position(|v| *v == a.0));
    let accessibility = std::mem::take(&mut scene.accessibility).into_iter().map(|a| a.1).collect();
    let mut root = super::root_object_full(&mut nib, top, objects, connections, accessibility, pairs);
    if let Some(list) = traits {
        let lists = nib.array("NSArray", vec![list]);
        root.values.iter_mut().find(|v| v.0 == "UINibTraitStorageListsKey").expect("a root object's").1 = lists;
    }
    Ok((nib::archive(root)?, std::mem::take(&mut nib.varied)))
}

/// A section header's or footer's nib: the owner, the first responder and
/// the view (`UICollectionReusableView`), its subviews compiled as a
/// container's, then the flags and its reuse identifier; the objects list a
/// safe-area guide after it (one probe). Its own constraints, outlets,
/// actions, colours and a custom class are refused.
/// A reusable view's nib, with the ids of the views whose variations it
/// compiled.
fn reusable_view_nib(settings: Settings, module: Option<&str>, v: Node) -> Result<(Vec<u8>, Vec<String>), String> {
    only_attributes(v, &[
        ("key", None), ("opaque", Some("NO")), ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")), ("contentMode", Some("center")),
        ("reuseIdentifier", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("id", None),
    ])?;
    only_children(v, &["rect", "autoresizingMask", "subviews", "color", "constraints", "connections"])?;
    if let Some(c) = children(v, "color").find(|c| !matches!(c.attribute("key"), Some("backgroundColor" | "tintColor"))) {
        return fail(format!("a collection reusable view's {} colour is not supported by this ibtool", c.attribute("key").unwrap_or("unkeyed")));
    }
    for required in ["opaque", "multipleTouchEnabled", "contentMode"] {
        if v.attribute(required).is_none() {
            return fail(format!("a collection reusable view without {required} is not supported by this ibtool"));
        }
    }
    for m in children(v, "autoresizingMask") {
        if m.has_children() || autoresizing_mask(m)? != 0 {
            return fail("a collection reusable view with an autoresizing mask is not supported by this ibtool");
        }
    }
    let name = view_name(attr(v, "id")?);
    let mut nib = Nib::new(settings);
    // Its size classes' variations, as a cell's (a corpus storyboard's
    // section header).
    if v.descendants().any(|d| d.has_tag_name("variation") && d.attribute("key") != Some("default") && d.children().any(|m| m.has_tag_name("mask"))) {
        nib.variations = Some(Vec::new());
    }
    let owner = proxy(&mut nib, "IBFilesOwner", "owner");
    let responder = proxy(&mut nib, "IBFirstResponder", "responder");
    let mut scene = Scene::new(attr(v, "id")?, module, v, Some(name.clone()));
    let mut subviews = Vec::new();
    let left_out = default_excluded_subviews(v)?;
    let mut deferred = Vec::new();
    for s in children(v, "subviews") {
        for c in s.children().filter(|c| c.is_element()) {
            let sv = subview(&mut nib, &mut scene, c)?;
            if c.attribute("id").is_some_and(|id| left_out.contains(&id)) {
                deferred.push((crate::nib::DEFERRED, sv));
            } else {
                subviews.push(sv);
            }
        }
    }
    // These nibs don't list placeholder guides: a subview's own safe-area
    // guide or a scroll view's guides are refused here.
    if !scene.unused_guides.is_empty() {
        return fail("a safe-area or scroll view guide in a cell, header or table is not supported by this ibtool");
    }
    if !scene.actions.is_empty() || !scene.segues.is_empty() || !scene.control_outlets.is_empty() || (!scene.view_outlets.is_empty() || !scene.view_collections.is_empty()) || !scene.pairs.is_empty() || !scene.accessibility.is_empty() {
        return fail("actions, outlets, segues, runtime attributes and accessibility settings in a collection reusable view are not supported by this ibtool");
    }
    let f = frame(v)?;
    let mut values = Vec::new();
    geometry(&mut values, &f);
    if !subviews.is_empty() {
        values.push(("UISubviews", nib.array("NSMutableArray", subviews)));
    }
    values.extend(deferred);
    // Its background colour after its subviews, its tint after clipping and
    // then its constraints; a custom class swaps it in after its reuse
    // identifier (one probe each, and one of all of them).
    if let Some(c) = child(v, "color", "backgroundColor") {
        values.push(("UIBackgroundColor", color(&mut nib, c)?));
    }
    values.push(("UIDeepDrawRect", Value::Bool(true)));
    values.push(("UIMultipleTouchEnabled", Value::Bool(true)));
    values.push(("UIAutoresizeSubviews", Value::Bool(true)));
    values.push(("UIContentMode", Value::Int(4)));
    if v.attribute("clipsSubviews").is_some() {
        values.push(("UIClipsToBounds", Value::Bool(true)));
    }
    if let Some(c) = child(v, "color", "tintColor") {
        values.push(("UITintColor", color(&mut nib, c)?));
    }
    if let Some(own) = own_constraints(&mut nib, &mut scene, v, &name)? {
        values.push(("UIViewAutolayoutConstraints", own));
    }
    values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
    nib.large_content(&mut values);
    values.push(("UIReuseIdentifier", nib.string(attr(v, "reuseIdentifier")?)));
    let object = if v.attribute("customClass").is_some() {
        let class = runtime_class_name(v, module, "UICollectionReusableView")?;
        values.push(("UIClassName", nib.string(&class)));
        values.push(("UIOriginalClassName", nib.string("UICollectionReusableView")));
        Object::new("UIClassSwapper", values)
    } else {
        Object::new("UICollectionReusableView", values)
    };
    let top = vec![owner, responder, Value::New(object.named(name.clone()))];
    let mut objects = vec![reference("owner"), reference("responder"), reference(name.clone())];
    // An unowned safe-area guide, in a document that uses safe areas only
    // (a corpus storyboard without them).
    if v.document().root_element().attribute("useSafeAreas") == Some("YES") {
        let identifier = nib.string("");
        objects.push(Value::New(Object::new("UILayoutGuide", vec![
            ("UILayoutGuideOwningView", Value::Nil),
            ("UILayoutGuideIdentifier", identifier),
            ("UILayoutGuideOwningViewIsLocked", Value::Bool(false)),
            ("UILayoutGuideShouldBeArchived", Value::Bool(false)),
            ("UILayoutGuideAllowsNegativeDimensions", Value::Bool(false)),
        ])));
    }
    if !scene.held_pulled.is_empty() {
        return fail("a collection reusable view's constraints on views deeper than their holder's subviews are not supported by this ibtool");
    }
    let mut queue: std::collections::VecDeque<String> = [name.clone()].into();
    while let Some(view) = queue.pop_front() {
        objects.extend(scene.own_constraints.iter().filter(|c| c.0 == view).map(|c| reference(c.1.clone())));
        for (_, s) in scene.subviews.iter().filter(|s| s.0.as_ref() == Some(&view)) {
            objects.push(reference(s.clone()));
            queue.push_back(s.clone());
        }
    }
    // Its outlets to its subviews, as a cell's, in byte order of their
    // names (one probe).
    let mut outlets = Vec::new();
    for c in children(v, "connections") {
        only_children(c, &["outlet"])?;
        for o in children(c, "outlet") {
            only_attributes(o, &[("property", None), ("destination", None), ("id", None)])?;
            let destination = view_name(attr(o, "destination")?);
            if !scene.subviews.iter().any(|s| s.1 == destination) {
                return fail("a collection reusable view's outlets to anything but its subviews are not supported by this ibtool");
            }
            outlets.push((attr(o, "property")?, destination));
        }
    }
    outlets.sort_by(|a, b| a.0.cmp(b.0));
    let connections = outlets.iter().map(|(label, destination)| outlet(&mut nib, label, &name, destination)).collect();
    // Its excluded constraints where the objects list them, and its trait
    // storage list, as a cell's.
    let holder = |n: &String| scene.own_constraints.iter().find(|c| &c.1 == n).map(|c| c.0.clone());
    let keys = super::variation_keys(&nib, &objects, &[], holder);
    for o in std::mem::take(&mut nib.withheld) {
        let n = o.name.clone().expect("named");
        let at = objects.iter().position(|x| matches!(x, Value::Ref(r) if *r == n)).ok_or("an excluded constraint a reusable view's objects don't list is not supported by this ibtool")?;
        objects[at] = Value::New(o);
    }
    let mut order = vec![name.clone()];
    order.extend(super::storage_walk(&keys, v, &mut Default::default()).into_iter().skip(1).map(view_name));
    let traits = super::trait_storage_list(&mut nib, &name, &order, &keys, &[], &[])?;
    let mut root = root_object(&mut nib, top, objects, connections);
    if let Some(list) = traits {
        let lists = nib.array("NSArray", vec![list]);
        root.values.iter_mut().find(|v| v.0 == "UINibTraitStorageListsKey").expect("a root object's").1 = lists;
    }
    Ok((nib::archive(root)?, std::mem::take(&mut nib.varied)))
}

/// A constraint Xcode makes between the cell's and its content view's
/// edges.
fn edge(cell: &str, content: &str, attribute: i64, identifier: Value) -> Object {
    Object::new("NSLayoutConstraint", vec![
        ("NSFirstItem", reference(cell)),
        ("NSFirstAttributeV2", Value::Int(attribute)),
        ("NSFirstAttribute", Value::Int(attribute)),
        ("NSSecondItem", reference(content)),
        ("NSSecondAttributeV2", Value::Int(attribute)),
        ("NSSecondAttribute", Value::Int(attribute)),
        ("NSShouldBeArchived", Value::Bool(true)),
        ("NSLayoutIdentifier", identifier),
    ])
}
