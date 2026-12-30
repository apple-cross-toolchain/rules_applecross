//! A controller whose nib holds its children: a tab bar controller
//! (docs/clean-room/ibtool.md, "Tab bar controllers") or a split view
//! controller ("Split view controllers"). Its children are view and table
//! view controllers and navigation controllers, as in their own nibs.

use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Tab,
    Split,
}

impl Kind {
    pub(super) fn class(self) -> &'static str {
        match self {
            Kind::Tab => "UITabBarController",
            Kind::Split => "UISplitViewController",
        }
    }

    /// A child's place among `UIChildViewControllers`: a split view
    /// controller's columns go master first; a tab bar controller's keep
    /// their document order.
    fn column(self, relationship: &str) -> usize {
        match (self, relationship) {
            (Kind::Split, "masterViewController") => 0,
            (Kind::Split, _) => 1,
            (Kind::Tab, _) => 0,
        }
    }
}

/// A child: a view or table view controller, or a navigation controller
/// with its root.
pub(super) enum Child<'r, 'a, 'i> {
    Controller(&'r RootController<'a, 'i>),
    Navigation(Node<'a, 'i>, &'r RootController<'a, 'i>),
}

/// The ids of a controller's children, with their relationships, in
/// document order.
pub(super) fn children_of<'a>(kind: Kind, node: Node<'a, '_>) -> Result<Vec<(&'a str, &'a str)>, String> {
    match kind {
        Kind::Tab => Ok(tab::tab_children(node)?.into_iter().map(|id| ("viewControllers", id)).collect()),
        Kind::Split => split::split_children(node),
    }
}

/// The controller's nib: a storyboard placeholder per controller it holds
/// (its children's and their roots', in reverse), the scene's own
/// placeholders, and the controller with its children (and a tab bar
/// controller's tab bar). `kids` are in document order.
///
/// `in_navigation`, a navigation controller whose root it is: the nib is
/// that controller's, holding it as its root (a corpus storyboard's tab bar
/// controller): it is a held controller too, its placeholder before its
/// children's, its own navigation item on the navigation bar, and
/// `UIParentViewController` the navigation controller, after that item;
/// the navigation controller and its bar are listed before it.
#[allow(clippy::too_many_arguments)]
pub(super) fn parent_controller_nib(
    settings: Settings,
    module: Option<&str>,
    kind: Kind,
    node: Node,
    kids: &[(&str, Child)],
    swapped: bool,
    nib_names: &HashMap<String, String>,
    in_navigation: Option<Node>,
) -> Result<(String, Vec<u8>), String> {
    let mut allowed = vec![
        ("id", None),
        ("customClass", None),
        ("customModule", None),
        ("customModuleProvider", None),
        ("storyboardIdentifier", None),
        ("useStoryboardIdentifierAsRestorationIdentifier", Some("YES")),
        ("userLabel", None),
        ("sceneMemberID", Some("viewController")),
    ];
    if kind == Kind::Tab {
        allowed.push(("title", None));
        allowed.extend(CONTROLLER_SETTINGS);
    }
    only_attributes(node, &allowed)?;
    let id = attr(node, "id")?;
    if let Some(identifier) = node.attribute("storyboardIdentifier") {
        if identifier.is_empty() || identifier.contains('/') || !identifier.is_ascii() {
            return fail(format!("storyboard identifier {identifier:?} is not supported by this ibtool"));
        }
    } else if node.attribute("useStoryboardIdentifierAsRestorationIdentifier").is_some() {
        return fail("useStoryboardIdentifierAsRestorationIdentifier without a storyboard identifier is not supported by this ibtool");
    }
    let class = kind.class();
    let name = match in_navigation {
        Some(nav) => {
            check_navigation_controller(nav)?;
            if kind != Kind::Tab || node.attribute("storyboardIdentifier").is_some() || node.attribute("customClass").is_some() || child(node, "navigationItem", "navigationItem").is_none() {
                return fail("a navigation controller's root container other than a plain tab bar controller with a navigation item is not supported by this ibtool");
            }
            // Its children's placeholders' outlets go otherwise beside
            // navigation children (a probe).
            if kids.iter().any(|k| matches!(k.1, Child::Navigation(..))) {
                return fail("a navigation controller's root tab bar controller with navigation children is not supported by this ibtool");
            }
            nav.attribute("storyboardIdentifier").map_or_else(|| format!("UINavigationController-{}", nav.attribute("id").unwrap_or_default()), str::to_string)
        }
        None => node.attribute("storyboardIdentifier").map_or_else(|| format!("{class}-{id}"), str::to_string),
    };
    let mut nib = Nib::new(settings);

    // The controllers it holds in preorder (each child, then a navigation
    // controller's root) with their original classes; their scenes'
    // storyboard placeholders come in reverse.
    let mut held: Vec<(String, &str)> = Vec::new();
    if in_navigation.is_some() {
        held.push(("controller".to_string(), class));
    }
    for (i, (_, k)) in kids.iter().enumerate() {
        match k {
            Child::Controller(r) => held.push((format!("child {i}"), r.original_class)),
            Child::Navigation(_, r) => {
                held.push((format!("child {i}"), "UINavigationController"));
                held.push((format!("child {i} root"), r.original_class));
            }
        }
    }
    let mut top = Vec::new();
    for (held_name, _) in held.iter().rev() {
        top.push(proxy(&mut nib, "UIStoryboardPlaceholder", &format!("{held_name} storyboard")));
    }
    top.push(proxy(&mut nib, "IBFilesOwner", "owner"));
    top.push(proxy(&mut nib, "IBFirstResponder", "responder"));
    top.push(proxy(&mut nib, "UIStoryboardPlaceholder", "storyboard"));
    // A custom object in its scene, of a custom class, its outlets to the
    // controller alone: top-level and listed before the controller, kept
    // alive by it after its children, its outlets after the scene outlet (a
    // corpus storyboard's tab bar controller's transition delegate); several
    // aren't established.
    let custom: Vec<Node> = node.parent().into_iter().flat_map(|o| children(o, "customObject")).collect();
    if custom.len() > 1 || (!custom.is_empty() && kind != Kind::Tab) {
        return fail("several custom objects in a container's scene, or one in a split view controller's, are not supported by this ibtool");
    }
    let mut custom_outlets = Vec::new();
    for o in &custom {
        only_attributes(*o, &[("id", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None)])?;
        if o.attribute("customClass").is_none() {
            return fail("a custom object without a class is not supported by this ibtool");
        }
        let object_name = format!("object {}", attr(*o, "id")?);
        for c in o.children().filter(|c| c.is_element()) {
            if !c.has_tag_name("connections") {
                return fail(format!("<{}> inside a container's custom object is not supported by this ibtool", c.tag_name().name()));
            }
            only_children(c, &["outlet"])?;
            for out in children(c, "outlet") {
                only_attributes(out, &[("property", None), ("destination", None), ("id", None)])?;
                if out.attribute("destination") != node.attribute("id") {
                    return fail("a container's custom object's outlets to anything but the container are not supported by this ibtool");
                }
                custom_outlets.push((attr(out, "property")?.to_string(), object_name.clone()));
            }
        }
        if node.descendants().any(|d| d.attribute("destination") == o.attribute("id")) {
            return fail("connections to a container's custom object are not supported by this ibtool");
        }
        let class = runtime_class_name(*o, module, "UICustomObject")?;
        let values = vec![("UIClassName", nib.string(&class)), ("UIOriginalClassName", nib.string("UICustomObject"))];
        top.push(Value::New(Object::new("UIClassSwapper", values).named(object_name)));
    }
    custom_outlets.sort();
    let custom_names: Vec<String> = custom.iter().map(|o| format!("object {}", o.attribute("id").unwrap_or_default())).collect();

    let mut values = Vec::new();
    // A tab bar controller's own navigation item, empty, is its first
    // value, listed after it (one probe); one with contents, or beside a
    // title or identifier, isn't established.
    let own_item = child(node, "navigationItem", "navigationItem");
    if let Some(item) = own_item {
        only_attributes(item, &[("key", Some("navigationItem")), ("id", None)])?;
        if kind != Kind::Tab || item.has_children() || node.attribute("title").is_some() || node.attribute("storyboardIdentifier").is_some() {
            return fail("a container's own navigation item, other than an empty tab bar controller's, is not supported by this ibtool");
        }
        let mut own = navigation_item(&mut nib, item, "own navigation item", id)?.value;
        if in_navigation.is_some() {
            if let Value::New(o) = &mut own {
                o.values.push(("UINavigationBar", reference("navigation bar")));
            }
        }
        values.push(("UINavigationItem", own));
    }
    if in_navigation.is_some() {
        values.push(("UIParentViewController", reference("navigation")));
    }
    if let Some(title) = node.attribute("title") {
        values.push(("UITitle", nib.text(id, "title", title)));
    }
    if let Some(identifier) = node.attribute("storyboardIdentifier") {
        values.push(("UIStoryboardIdentifier", nib.string(identifier)));
        if node.attribute("useStoryboardIdentifierAsRestorationIdentifier").is_some() {
            values.push(("UIRestorationIdentifier", nib.string(identifier)));
        }
    }
    // The children are archived in column order, and listed among the
    // objects in their relationships' order; then, in that order, each
    // child's parts (a view controller's navigation item and tab bar item;
    // a navigation controller's bar, tab bar item and root), then the
    // roots' navigation items.
    let mut columns: Vec<usize> = (0..kids.len()).collect();
    columns.sort_by_key(|i| kind.column(kids[*i].0));
    let mut listed: Vec<usize> = (0..kids.len()).collect();
    listed.sort_by_key(|i| kids[*i].0);
    let mut parts: Vec<Vec<Value>> = Vec::new();
    let mut deeper: Vec<Vec<Value>> = Vec::new();
    let mut child_values: Vec<Value> = Vec::new();
    let mut items = Vec::new();
    // A navigation child's root's segue templates (objects, then outlets
    // to its root), after that child's deeper parts, and the child's index.
    let mut template_objects: Vec<Value> = Vec::new();
    let mut template_child = None;
    let mut plain_template = false;
    let mut template_outlets: Vec<(String, String)> = Vec::new();
    // The children's bar button items, by child, after every child's
    // parts, and their actions (selector, item, controller) after the scene
    // outlet by selector (four probes, children and navigation roots).
    let mut bar_items: Vec<(usize, Vec<String>)> = Vec::new();
    // A child controller's gesture recognizers: top-level and listed after
    // the parent in reverse document order, their actions after the scene
    // outlet by selector (a corpus storyboard); one child's only.
    let mut child_gestures: Vec<String> = Vec::new();
    let mut gesture_actions: Vec<(String, String, String)> = Vec::new();
    let mut bar_actions: Vec<(String, String, String)> = Vec::new();
    // A navigation child's root's bar button items' segues: `perform:` on
    // their templates, after the other connections, in the children's order
    // (a corpus storyboard's three).
    let mut bar_performs: Vec<(String, String)> = Vec::new();
    let mut take_bar = |i: usize, embedded: &mut Embedded, controller: &str, performs_ok: bool| -> Result<(), String> {
        if embedded.bar_items.is_empty() {
            return Ok(());
        }
        if (!performs_ok && !embedded.templates.performs.is_empty()) || embedded.bar_actions.iter().any(|a| a.2 != 0) {
            return fail("a child's bar button items with segues or custom views' actions are not supported by this ibtool");
        }
        bar_performs.extend(std::mem::take(&mut embedded.templates.performs));
        bar_items.push((i, std::mem::take(&mut embedded.bar_items)));
        bar_actions.extend(std::mem::take(&mut embedded.bar_actions).into_iter().map(|(selector, item, _)| (selector, item, controller.to_string())));
        Ok(())
    };
    for &i in &columns {
        let (_, k) = &kids[i];
        let child_name = format!("child {i}");
        let item_name = format!("child {i} tab bar item");
        let no_segues = |r: &RootController| r.view_segues.is_empty() && r.own_segues.is_empty();
        let mut own_parts = Vec::new();
        let mut own_deeper = Vec::new();
        match k {
            Child::Controller(r) => {
                let (item, explicit) = match kind {
                    Kind::Tab => {
                        let (item, explicit) = tab::tab_bar_item(&mut nib, r.vc, &item_name)?;
                        (Some(item), explicit)
                    }
                    Kind::Split => (None, false),
                };
                if kind == Kind::Split {
                    check_settings_place(r.vc, nib.platform, SettingsPlace { embedded: true, deeper: true, ..SettingsPlace::default() })?;
                }
                let mut embedded = embedded_controller(&mut nib, r, &child_name, "controller", None, item, nib_names)?;
                if !embedded.item_pairs.is_empty() || !embedded.gesture_delegates.is_empty() {
                    return fail("runtime attributes of a child's bar button items, or its gesture recognizers' delegates, are not supported by this ibtool");
                }
                if !embedded.gestures.is_empty() {
                    if !child_gestures.is_empty() || !embedded.bar_items.is_empty() || kind == Kind::Split {
                        return fail("several children's gesture recognizers, one beside bar button items, or a split view child's, are not supported by this ibtool");
                    }
                    child_gestures = std::mem::take(&mut embedded.gestures);
                    gesture_actions = std::mem::take(&mut embedded.gesture_actions);
                }
                let has_bar_items = !embedded.bar_items.is_empty();
                take_bar(i, &mut embedded, &child_name, false)?;
                if let Some(n) = &embedded.navigation_item {
                    own_parts.push(reference(n.clone()));
                }
                if explicit {
                    own_parts.push(reference(item_name.clone()));
                }
                // Its segues' templates among its own parts, after its tab
                // bar item, their outlets to it with the others' (a corpus
                // storyboard's container view); one child's only, without a
                // navigation item, bar button items or recognizers.
                if !no_segues(r) {
                    if !template_objects.is_empty() || template_child.is_some() || plain_template || embedded.navigation_item.is_some()
                        || !embedded.templates.performs.is_empty() || !embedded.gestures.is_empty() || has_bar_items
                    {
                        return fail("a child controller with segues beside other children's, a navigation item, bar button items or recognizers is not supported by this ibtool");
                    }
                    plain_template = true;
                    own_parts.append(&mut embedded.templates.objects);
                    template_outlets.extend(std::mem::take(&mut embedded.templates.outlets).into_iter().map(|t| (t, child_name.clone())));
                }
                child_values.push(embedded.value);
            }
            Child::Navigation(nav, r) => {
                check_navigation_controller(*nav)?;
                if kind == Kind::Split {
                    let named = nav.attribute("storyboardIdentifier").is_some();
                    if named && (nav.attributes().any(|a| CONTROLLER_SETTINGS.iter().any(|s| s.0 == a.name())) || children(*nav, "extendedEdge").next().is_some()) {
                        return fail("the settings of a split view controller's navigation controller with an identifier are not supported by this ibtool");
                    }
                }
                let root_name = format!("child {i} root");
                let title = navigation_title(&mut nib, *nav)?;
                // An identified child is swapped in for its class, its
                // identifiers after its title and tab bar item and before
                // its parent (a corpus storyboard's split view child; ten
                // probes, titled and in a tab bar controller too).
                let identified = nav.attribute("storyboardIdentifier").is_some();
                let (item, explicit) = match kind {
                    Kind::Tab => {
                        let (item, explicit) = tab::tab_bar_item(&mut nib, *nav, &item_name)?;
                        (Some(item), explicit)
                    }
                    Kind::Split => {
                        if child(*nav, "tabBarItem", "tabBarItem").is_some() {
                            return fail("a split view controller's navigation controller with a tab bar item is not supported by this ibtool");
                        }
                        (None, false)
                    }
                };
                // Its root's own tab bar item, before its navigation item and
                // listed after it (a corpus storyboard), as in a navigation
                // controller's own nib.
                let root_tab_name = format!("{root_name} tab bar item");
                let root_tab = match child(r.vc, "tabBarItem", "tabBarItem") {
                    Some(_) if kind == Kind::Tab => Some(tab::tab_bar_item(&mut nib, r.vc, &root_tab_name)?.0),
                    Some(_) => return fail("a split view controller's navigation root with a tab bar item is not supported by this ibtool"),
                    None => None,
                };
                let has_root_tab = root_tab.is_some();
                let mut embedded = embedded_controller(&mut nib, r, &root_name, &child_name, Some(&format!("{child_name} bar")), root_tab, nib_names)?;
                if !embedded.item_pairs.is_empty() || !embedded.gesture_delegates.is_empty() {
                    return fail("runtime attributes of a child's bar button items, or its gesture recognizers' delegates, are not supported by this ibtool");
                }
                let bar_segues = no_segues(r) && !embedded.templates.performs.is_empty();
                take_bar(i, &mut embedded, &root_name, bar_segues)?;
                // Its root's segues (Xcode's master-detail template): the
                // templates after the child's deeper parts, before the next
                // child's (a corpus tab bar controller's), their outlets to
                // the root after the scene's (one corpus storyboard, two
                // ways).
                if !no_segues(r) {
                    if !template_objects.is_empty() || plain_template || !embedded.templates.performs.is_empty() || !embedded.gestures.is_empty() {
                        return fail("segues from more than one child, or with bar button items or gestures, are not supported by this ibtool");
                    }
                    template_objects.extend(std::mem::take(&mut embedded.templates.objects));
                    template_child = Some(i);
                    template_outlets.extend(std::mem::take(&mut embedded.templates.outlets).into_iter().map(|t| (t, root_name.clone())));
                }
                let root_item = embedded.navigation_item.clone();
                // Its root's bar button items' templates, after its
                // navigation and tab bar items, their outlets to the root
                // with the others'.
                let mut bar_templates = Vec::new();
                if bar_segues {
                    bar_templates = std::mem::take(&mut embedded.templates.objects);
                    template_outlets.extend(std::mem::take(&mut embedded.templates.outlets).into_iter().map(|t| (t, root_name.clone())));
                }
                child_values.push(navigation_controller(&mut nib, module, *nav, &child_name, embedded, &root_name, identified, title, Some((item, "controller")))?);
                own_parts.push(reference(format!("{child_name} bar")));
                if explicit {
                    own_parts.push(reference(item_name.clone()));
                }
                own_parts.push(reference(root_name));
                if let Some(n) = root_item {
                    own_deeper.push(reference(n));
                }
                if has_root_tab {
                    own_deeper.push(reference(root_tab_name));
                }
                own_deeper.extend(bar_templates);
            }
        }
        parts.push(own_parts);
        deeper.push(own_deeper);
        if kind == Kind::Tab {
            items.push(reference(item_name));
        }
    }
    // Back from column order to the objects' order.
    let at = |i: usize| columns.iter().position(|c| *c == i).unwrap_or(0);
    let child_refs = || columns.iter().map(|i| reference(format!("child {i}"))).collect::<Vec<Value>>();
    if !kids.is_empty() {
        values.push(("UIChildViewControllers", nib.array("NSMutableArray", child_values)));
    }
    if !custom_names.is_empty() {
        if !child_gestures.is_empty() {
            return fail("a container's custom object beside its children's gesture recognizers is not supported by this ibtool");
        }
        let alive = custom_names.iter().map(|n| reference(n.clone())).collect();
        values.push(("UITopLevelObjectsToKeepAliveFromStoryboard", nib.array("NSArray", alive)));
    }
    if kind == Kind::Tab {
        check_tab_settings(node, in_navigation.is_none() && custom_names.is_empty())?;
    }
    values.extend(controller_settings(node, None)?);
    match kind {
        Kind::Tab => {
            values.push(("UITabBar", tab::tab_bar(&mut nib, node, items, "controller")?));
            values.push(("UICustomizableViewControllers", nib.array("NSMutableArray", child_refs())));
            values.push(("UIViewControllers", nib.array("NSMutableArray", child_refs())));
        }
        Kind::Split => values.push(("UISplitViewControllerPrimaryEdge", Value::Int(0))),
    }
    let controller = if (swapped && in_navigation.is_none()) || node.attribute("customClass").is_some() {
        let runtime = runtime_class_name(node, module, class)?;
        values.push(("UIClassName", nib.string(&runtime)));
        values.push(("UIOriginalClassName", nib.string(class)));
        Object::new("UIClassSwapper", values)
    } else {
        Object::new(class, values)
    };
    // The navigation controller holding it, loaded in its stead.
    let loaded = if in_navigation.is_some() { "navigation" } else { "controller" };
    match in_navigation {
        Some(nav) => {
            if !custom_names.is_empty() || !child_gestures.is_empty() {
                return fail("a navigation controller's root tab bar controller with custom objects or recognizers is not supported by this ibtool");
            }
            let root = Embedded {
                value: Value::New(controller.named("controller")),
                templates: segue::Templates { external: Vec::new(), array: None, objects: Vec::new(), outlets: Vec::new(), performs: Vec::new() },
                navigation_item: Some("own navigation item".to_string()),
                bar_items: Vec::new(),
                bar_actions: Vec::new(),
                gestures: Vec::new(),
                gesture_actions: Vec::new(),
                item_outlets: Vec::new(),
                item_pairs: Vec::new(),
                gesture_delegates: Vec::new(),
            };
            let title = navigation_title(&mut nib, nav)?;
            top.push(navigation_controller(&mut nib, module, nav, "navigation", root, "controller", swapped, title, None)?);
        }
        None => top.push(Value::New(controller.named("controller"))),
    }
    top.extend(child_gestures.iter().map(|g| reference(g.clone())));

    let mut objects: Vec<Value> = held.iter().rev().map(|(n, _)| reference(format!("{n} storyboard"))).collect();
    objects.extend([reference("owner"), reference("responder"), reference("storyboard")]);
    objects.extend(custom_names.iter().map(|n| reference(n.clone())));
    if in_navigation.is_some() {
        objects.extend([reference("navigation"), reference("navigation bar")]);
    }
    objects.push(reference("controller"));
    if own_item.is_some() {
        if !child_gestures.is_empty() {
            return fail("a tab bar controller's own navigation item beside its children's gesture recognizers is not supported by this ibtool");
        }
        objects.push(reference("own navigation item"));
    }
    objects.extend(child_gestures.iter().map(|g| reference(g.clone())));
    if kind == Kind::Tab {
        objects.push(reference("tab bar"));
    }
    objects.extend(listed.iter().map(|i| reference(format!("child {i}"))));
    for &i in &listed {
        objects.append(&mut parts[at(i)]);
    }
    for &i in &listed {
        objects.append(&mut deeper[at(i)]);
        if template_child == Some(i) {
            objects.append(&mut template_objects);
        }
    }
    for &i in &listed {
        for (_, names) in bar_items.iter().filter(|b| b.0 == i) {
            objects.extend(names.iter().map(|n| reference(n.clone())));
        }
    }
    // The controller's storyboard outlet, then the others in preorder,
    // stably by their controllers' original classes. A collection view
    // controller doesn't sort so: as the root of a tab bar controller's one
    // navigation controller it follows it (twelve probes). It is accepted
    // there, before a split view controller's plain view controller (twelve
    // more) and among its own kind; elsewhere its place isn't established.
    let mut connections = vec![outlet(&mut nib, "storyboard", loaded, "storyboard")];
    let mut by_class = held.clone();
    let classes: Vec<&str> = held.iter().map(|h| h.1).collect();
    match (class, &classes[..]) {
        ("UITabBarController", ["UINavigationController", "UICollectionViewController"]) => {}
        ("UISplitViewController", ["UICollectionViewController", "UIViewController"]) => {}
        (_, all) if all.contains(&"UICollectionViewController") && all.iter().any(|c| *c != "UICollectionViewController") => {
            return fail("a collection view controller among other controllers of a container is not supported by this ibtool");
        }
        _ => by_class.sort_by(|a, b| a.1.cmp(b.1)),
    }
    for (held_name, _) in &by_class {
        connections.push(outlet(&mut nib, "storyboard", held_name, &format!("{held_name} storyboard")));
    }
    connections.push(outlet(&mut nib, "sceneViewController", "owner", loaded));
    for (property, object) in &custom_outlets {
        connections.push(outlet(&mut nib, property, object, "controller"));
    }
    for (template, root) in &template_outlets {
        connections.push(outlet(&mut nib, "viewController", template, root));
    }
    // Sharing a selector, children's actions keep the children's order (two
    // probes); within one child it isn't established.
    bar_actions.sort_by(|a, b| a.0.cmp(&b.0));
    if bar_actions.windows(2).any(|w| w[0].0 == w[1].0 && w[0].2 == w[1].2) {
        return fail("a child's bar button items' actions sharing a selector are not supported by this ibtool");
    }
    for (selector, item, controller) in &bar_actions {
        connections.push(event_connection(&mut nib, selector, item, controller));
    }
    if !bar_performs.is_empty() && !bar_actions.is_empty() {
        return fail("children's bar button items' segues beside their actions are not supported by this ibtool");
    }
    for (item, template) in &bar_performs {
        connections.push(event_connection(&mut nib, "perform:", item, template));
    }
    if !gesture_actions.is_empty() && (!bar_actions.is_empty() || !template_outlets.is_empty()) {
        return fail("a child's gesture recognizers beside bar button items' actions or segues are not supported by this ibtool");
    }
    for (selector, gesture, target) in &gesture_actions {
        connections.push(event_connection(&mut nib, selector, gesture, target));
    }
    Ok((name, nib::archive(root_object(&mut nib, top, objects, connections))?))
}
