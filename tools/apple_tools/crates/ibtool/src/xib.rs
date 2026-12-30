//! iOS xibs, as `ibtool --compile X.nib … X.xib` compiles them; see
//! docs/clean-room/ibtool.md.
//!
//! Xcode's nib of a xib holding one view is the view nib it compiles for a
//! storyboard scene with that view (`<vc>-view-<view>.nib`), but for the
//! File's Owner: the xib's owner is the nib's own `IBFilesOwner` proxy, where
//! a scene's controller is an `UpstreamPlaceholder` of its own, and the
//! owner's `view` outlet is there only when the xib has it. So the xib is
//! rewritten as that one-scene storyboard, its owner the scene's controller,
//! and compiled by the storyboard compiler, which leaves the placeholder out.

use roxmltree::{Document, Node};

/// The id the scene's controller takes; a xib's own ids are Interface
/// Builder's `abc-de-fgh` or the placeholders' negative numbers.
const CONTROLLER: &str = "xib-files-owner";

/// The views that may be top-level beside a xib's view, compiled as its
/// subviews are (the views a storyboard compiles, as `subview` does).
pub(crate) const BESIDE_VIEWS: [&str; 9] = ["view", "label", "button", "textField", "imageView", "tableView", "collectionView", "webView", "wkWebView"];

fn fail<T>(msg: impl Into<String>) -> Result<T, String> {
    Err(msg.into())
}

/// The nib of an iOS xib.
pub fn compile(xml: &str, minimum_deployment_target: Option<&str>, module: Option<&str>, localizable: bool) -> Result<Vec<u8>, String> {
    compile_with(xml, minimum_deployment_target, module, localizable, false, None)
}

/// An idiom's nib directory: its suffix (`~iphone`, `~ipad`) and files.
pub type IdiomNibs = (&'static str, Vec<(&'static str, Vec<u8>)>);

/// A xib deploying before iOS 8, as Xcode compiles it (`Idiom`): a nib
/// directory for each target device (`pad`). `None` for a xib from iOS 8
/// on, a single nib.
pub fn compile_idioms(xml: &str, minimum_deployment_target: Option<&str>, module: Option<&str>, localizable: bool, devices: &[bool]) -> Result<Option<Vec<IdiomNibs>>, String> {
    let doc = Document::parse(xml).map_err(|e| e.to_string())?;
    if crate::storyboard::refuse_before_ios8(doc.root_element()).is_ok() {
        return Ok(None);
    }
    if doc.root_element().attribute("type") != Some("com.apple.InterfaceBuilder3.CocoaTouch.XIB") {
        return fail("an iPad xib deploying before iOS 8 is not supported by this ibtool");
    }
    // Without a target device Xcode writes nothing (a probe).
    if devices.is_empty() {
        return fail("a xib deploying before iOS 8 without a target device is not supported by this ibtool");
    }
    let mut out = Vec::new();
    for &pad in devices {
        let mut files = Vec::new();
        for (name, runtime) in [("objects-8.0+.nib", false), ("runtime.nib", true)] {
            let idiom = crate::storyboard::Idiom { pad, runtime };
            files.push((name, compile_with(xml, minimum_deployment_target, module, localizable, false, Some(idiom))?));
        }
        out.push((if pad { "~ipad" } else { "~iphone" }, files));
    }
    Ok(Some(out))
}

/// The id of the placeholder view a lone table, collection or web view is
/// compiled beside, which the nib leaves out.
const PLACEHOLDER: &str = "xib-placeholder-view";

/// `placeholder`: whether the xib's view is the placeholder a lone view was
/// given, its owner's `view` outlet then the lone view's.
fn compile_with(xml: &str, minimum_deployment_target: Option<&str>, module: Option<&str>, localizable: bool, placeholder: bool, idiom: Option<crate::storyboard::Idiom>) -> Result<Vec<u8>, String> {
    let doc = Document::parse(xml).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    // An iPad xib compiles as any other (one probe).
    let kind = root.attribute("type");
    if !matches!(kind, Some("com.apple.InterfaceBuilder3.CocoaTouch.XIB" | "com.apple.InterfaceBuilder3.CocoaTouch.iPad.XIB" | "com.apple.InterfaceBuilder.AppleTV.XIB")) {
        return fail("only iOS and tvOS xibs are supported by this ibtool");
    }
    if idiom.is_none() {
        crate::storyboard::refuse_before_ios8(root)?;
    }
    if doc.descendants().any(|d| d.attribute("id") == Some(CONTROLLER)) {
        return fail(format!("an object with id {CONTROLLER} is not supported by this ibtool"));
    }
    let objects = elements(root).find(|c| c.has_tag_name("objects")).ok_or("a xib in the archive format before Xcode 5 is not supported by this ibtool")?;
    // A main window xib, its window beside the app delegate and a
    // container controller, is compiled on its own.
    if elements(objects).any(|o| o.has_tag_name("window")) {
        if idiom.is_some() {
            return fail("a main window xib deploying before iOS 8 is not supported by this ibtool");
        }
        if kind == Some("com.apple.InterfaceBuilder.AppleTV.XIB") {
            return fail("a tvOS main window xib is not supported by this ibtool");
        }
        return crate::storyboard::compile_xib_window(xml, minimum_deployment_target, module, localizable);
    }
    if kind == Some("com.apple.InterfaceBuilder.AppleTV.XIB") {
        crate::storyboard::check_tvos(root)?;
    }
    let mut owner = None;
    let mut responder = None;
    let mut view = None;
    // Table view cells and views after a top-level view, compiled into its
    // nib.
    let mut cells: Vec<Node> = Vec::new();
    // Or one of those views alone, compiled beside a placeholder view the
    // nib then leaves out.
    let mut lone = None;
    // Gesture recognizers beside a view, its nib's own top-level objects.
    let mut recognizers: Vec<Node> = Vec::new();
    // Or a view controller alone, its view the xib's, archived inside it.
    let mut controller_node = None;
    for o in elements(objects) {
        match (o.tag_name().name(), o.attribute("placeholderIdentifier")) {
            ("placeholder", Some("IBFilesOwner")) if owner.is_none() => owner = Some(o),
            ("placeholder", Some("IBFirstResponder")) if responder.is_none() => {
                if elements(o).next().is_some() || o.attribute("customClass").is_some_and(|c| c != "UIResponder") {
                    return fail("a first responder with connections or a class of its own is not supported by this ibtool");
                }
                responder = Some(o.attribute("id").ok_or("a first responder without an id")?);
            }
            ("view" | "collectionReusableView" | "tableViewCell" | "collectionViewCell", _) if view.is_none() && lone.is_none() => view = Some(o),
            (tag, _) if view.is_none() && lone.is_none() && BESIDE_VIEWS.contains(&tag) => lone = Some(o),
            // Beside a lone view too: the placeholder view's then (below).
            (tag, _) if (view.is_some_and(|v| v.has_tag_name("view")) || lone.is_some()) && (tag == "tableViewCell" || tag == "customObject" || BESIDE_VIEWS.contains(&tag)) => cells.push(o),
            (tag, _) if view.is_some_and(|v| v.has_tag_name("view")) && lone.is_none() && tag.ends_with("GestureRecognizer") => recognizers.push(o),
            ("viewController", _) if view.is_none() && lone.is_none() && controller_node.is_none() => controller_node = Some(o),
            (tag, _) => return fail(format!("a xib's top-level {tag} beside its one view is not supported by this ibtool")),
        }
    }
    let owner = owner.ok_or("a xib without a File's Owner is not supported by this ibtool")?;
    // A plain view controller alone is a `UIViewController` holding its
    // view as `UIView`, top-level after the placeholders and listed before
    // the view (a corpus launch screen); its legacy layout guides, unused,
    // are Interface Builder's alone.
    let mut in_controller = false;
    if let Some(vc) = controller_node {
        if view.is_some() || lone.is_some() || !cells.is_empty() || !recognizers.is_empty() {
            return fail("a xib's top-level viewController beside its one view is not supported by this ibtool");
        }
        if vc.attributes().any(|a| a.name() != "id") || elements(owner).next().is_some() {
            return fail("a xib's top-level viewController with attributes or an owner with connections is not supported by this ibtool");
        }
        let mut controller_view = None;
        for c in elements(vc) {
            match c.tag_name().name() {
                "view" if c.attribute("key") == Some("view") && controller_view.is_none() => controller_view = Some(c),
                "point" if canvas(&c) => {}
                "layoutGuides" => {
                    for g in elements(c) {
                        let id = g.attribute("id").ok_or("a layout guide without an id")?;
                        if !g.has_tag_name("viewControllerLayoutGuide") || doc.descendants().any(|d| d != g && d.attributes().any(|a| a.value() == id)) {
                            return fail("a xib's top-level viewController's layout guides in use are not supported by this ibtool");
                        }
                    }
                }
                other => return fail(format!("<{other}> inside a xib's top-level viewController is not supported by this ibtool")),
            }
        }
        view = Some(controller_view.ok_or("a xib's top-level viewController without a view")?);
        in_controller = true;
    }
    // A lone view (a table view controller's template, say) is the root
    // beside a placeholder view, which the nib leaves out: its values,
    // objects and outlets are as beside a view (three probes).
    // An empty xib (Xcode's Empty template) is its placeholders alone, as
    // the placeholder view leaves them (one probe).
    if lone.is_some() || (view.is_none() && cells.is_empty()) {
        if placeholder {
            return fail("a xib's lone view beside a placeholder");
        }
        let stub = format!("<view contentMode=\"scaleToFill\" id=\"{PLACEHOLDER}\">\n<rect key=\"frame\" x=\"0.0\" y=\"0.0\" width=\"0.0\" height=\"0.0\"/>\n<autoresizingMask key=\"autoresizingMask\"/>\n</view>\n");
        let at = lone.map_or(objects.range().end - "</objects>".len(), |l| l.range().start);
        if !xml[..objects.range().end].ends_with("</objects>") {
            return fail("a xib's objects element");
        }
        let rewritten = format!("{}{stub}{}", &xml[..at], &xml[at..]);
        return compile_with(&rewritten, minimum_deployment_target, module, localizable, true, idiom);
    }
    let view = view.ok_or("a xib without a top-level view is not supported by this ibtool")?;

    // A cell is a prototype cell's nib, with its safe-area guide.
    if view.has_tag_name("tableViewCell") || view.has_tag_name("collectionViewCell") {
        if idiom.is_some() {
            return fail("a cell's xib deploying before iOS 8 is not supported by this ibtool");
        }
        // Its outlets are the cell nib's (`table::cell_nib`).
        let outlets_only = elements(owner).all(|c| c.has_tag_name("connections") && elements(c).all(|o| o.has_tag_name("outlet")));
        if elements(owner).next().is_some() && (!outlets_only || !view.has_tag_name("tableViewCell")) {
            return fail("a File's Owner's connections beside a cell are not supported by this ibtool");
        }
        let safe_area = |c: &Node| c.has_tag_name("viewLayoutGuide") && c.attribute("key") == Some("safeArea");
        let cell = without(xml, view, |c| canvas(c) || safe_area(c));
        let document = format!("{}{cell}{}", &xml[..view.range().start], &xml[view.range().end..]);
        let guide = elements(view).find(|c| safe_area(c)).map(|c| c.attribute("id").ok_or("a safe-area guide without an id")).transpose()?;
        return if view.has_tag_name("tableViewCell") {
            crate::storyboard::compile_xib_cell(&document, minimum_deployment_target, module, localizable, guide)
        } else {
            crate::storyboard::compile_xib_collection_cell(&document, minimum_deployment_target, module, localizable, guide)
        };
    }
    let owner_id = owner.attribute("id").ok_or("a File's Owner without an id")?;
    if view.attribute("key").is_some() && !in_controller {
        return fail("a keyed top-level view is not supported by this ibtool");
    }

    // The owner, as the scene's controller: its class and its outlets (its
    // `view` outlet among them when the xib has one), its view the xib's.
    let mut controller = format!("<viewController id=\"{CONTROLLER}\"");
    for (name, value) in owner.attributes().map(|a| (a.name(), a.value())) {
        match name {
            "placeholderIdentifier" | "id" | "userLabel" => {}
            "customClass" | "customModule" | "customModuleProvider" => controller.push_str(&format!(" {name}=\"{}\"", escape(value))),
            _ => return fail(format!("a File's Owner's {name} is not supported by this ibtool")),
        }
    }
    controller.push_str(" sceneMemberID=\"viewController\">\n");
    let view_id = view.attribute("id").ok_or("a view without an id")?;
    let mut outlets = String::new();
    for c in elements(owner) {
        if !c.has_tag_name("connections") {
            return fail(format!("a File's Owner's {} is not supported by this ibtool", c.tag_name().name()));
        }
        for o in elements(c) {
            if o.has_tag_name("outlet") && o.attribute("property") == Some("view") && o.attribute("destination") != Some(view_id) && !placeholder {
                return fail("a File's Owner's view outlet to anything but the top-level view is not supported by this ibtool");
            }
            outlets.push_str(&xml[o.range()]);
            outlets.push('\n');
        }
    }
    // Actions and outlets to the owner are the controller's.
    let retarget = |text: &str| text.replace(&format!("destination=\"{owner_id}\""), &format!("destination=\"{CONTROLLER}\""));
    let text = without(xml, view, canvas);
    let tag = format!("<{}", view.tag_name().name());
    let keyed = if in_controller { text } else { text.replacen(&tag, &format!("{tag} key=\"view\""), 1) };
    controller.push_str(&retarget(&keyed));
    controller.push('\n');
    if !outlets.is_empty() {
        controller.push_str(&format!("<connections>\n{}</connections>\n", retarget(&outlets)));
    }
    controller.push_str("</viewController>\n");
    // Actions sent to the first responder are the scene's.
    let responder = responder.map_or(String::new(), |id| format!("<placeholder placeholderIdentifier=\"IBFirstResponder\" id=\"{}\" sceneMemberID=\"firstResponder\"/>\n", escape(id)));
    // Cells beside the view follow the controller, their canvas places
    // left out.
    let safe_area = |c: &Node| c.has_tag_name("viewLayoutGuide") && c.attribute("key") == Some("safeArea");
    let cell_text: String = cells.iter().map(|c| retarget(&without(xml, *c, |d| canvas(d) || safe_area(d))) + "\n").collect();
    let cell_guides = cells.iter().filter(|c| elements(**c).any(|d| safe_area(&d))).filter_map(|c| c.attribute("id").map(str::to_string)).collect();
    let recognizer_text: String = recognizers.iter().map(|r| retarget(&without(xml, *r, canvas)) + "\n").collect();
    let scene = format!("<scenes>\n<scene sceneID=\"{CONTROLLER}-scene\">\n<objects>\n{controller}{responder}{cell_text}{recognizer_text}</objects>\n</scene>\n</scenes>");

    // The document's own attributes, as a storyboard's, with the scene as
    // its initial controller.
    let head_end = xml[root.range().start..].find('>').map(|i| root.range().start + i).ok_or("a xib's document element")?;
    let mut head = xml[root.range().start..head_end].trim_end_matches('/').to_string();
    let storyboard_kind = if kind == Some("com.apple.InterfaceBuilder.AppleTV.XIB") { "com.apple.InterfaceBuilder.AppleTV.Storyboard" } else { "com.apple.InterfaceBuilder3.CocoaTouch.Storyboard.XIB" };
    head = head.replacen(&format!("type=\"{}\"", kind.unwrap_or_default()), &format!("type=\"{storyboard_kind}\""), 1);
    if root.attribute("initialViewController").is_some() {
        return fail("a xib's initialViewController is not supported by this ibtool");
    }
    head.push_str(&format!(" initialViewController=\"{CONTROLLER}\""));
    let storyboard = format!("{}{head}{}{scene}{}", &xml[..root.range().start], &xml[head_end..objects.range().start], &xml[objects.range().end..]);

    // Its first responder's place among its view and cells, which the nib
    // keeps.
    let roots: Vec<Node> = elements(objects).filter(|o| *o == view || cells.contains(o)).collect();
    let responder_at = match elements(objects).position(|o| o.attribute("placeholderIdentifier") == Some("IBFirstResponder")) {
        Some(r) => roots.iter().filter(|o| elements(objects).position(|e| e == **o) < Some(r)).count(),
        None => 0,
    };
    let freeform = elements(objects)
        .filter(|o| elements(*o).any(|c| c.has_tag_name("freeformSimulatedSizeMetrics") && c.attribute("key") == Some("simulatedDestinationMetrics")))
        .filter_map(|o| o.attribute("id").map(str::to_string))
        .collect();
    let layout = crate::storyboard::XibLayout { responder_at, cell_guides, placeholder, in_controller, idiom, freeform };
    let compiled = crate::storyboard::compile_xib(&storyboard, minimum_deployment_target, module, localizable, &layout)?;
    let name = format!("{CONTROLLER}-view-{view_id}.nib");
    compiled.files.into_iter().find(|f| f.0 == name).map(|f| f.1).ok_or_else(|| "the xib's view compiled to no nib".to_string())
}

/// Where a top-level object sits on Interface Builder's canvas, and the
/// bars and screen it's shown with there (`simulated…Metrics`), the
/// editor's alone.
fn canvas(c: &Node) -> bool {
    match c.attribute("key") {
        Some("canvasLocation") => c.has_tag_name("point"),
        Some(key) => key.starts_with("simulated") && key.ends_with("Metrics"),
        None => false,
    }
}

/// `n`'s text without its children `leave_out` takes.
fn without(xml: &str, n: Node, leave_out: impl Fn(&Node) -> bool) -> String {
    let mut text = String::new();
    let mut at = n.range().start;
    for c in elements(n).filter(|c| leave_out(c)) {
        text.push_str(&xml[at..c.range().start]);
        at = c.range().end;
    }
    text.push_str(&xml[at..n.range().end]);
    text
}

fn elements<'a, 'i>(n: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(|c| c.is_element())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}
