//! What is in the file of a page, as a tree of elements and text.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{Attribute, ParseOpts, QualName, parse_document};

/// How long one page may take. A website can write a file that takes for ever to understand.
const TIME: Duration = Duration::from_secs(2);
/// How much to read between two looks at the clock.
const PIECE: usize = 4096;

/// The number of a part of the page.
pub type Id = usize;

/// The whole page has this number.
pub const PAGE: Id = 0;

/// A page as a tree. Its parts are in the order in which the page has them.
pub struct Tree(Vec<Part>);

pub struct Part {
    pub what: What,
    parent: Option<Id>,
    first: Option<Id>,
    last: Option<Id>,
    before: Option<Id>,
    after: Option<Id>,
}

pub enum What {
    Text(String),
    Element(Element),
    /// The page itself, a comment, or what is in a template. None of them shows.
    Other,
}

pub struct Element {
    /// In small letters.
    pub name: Rc<QualName>,
    attributes: Vec<Attribute>,
}

impl Element {
    pub fn name(&self) -> &str {
        &self.name.local
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let mut attributes = self.attributes.iter();
        attributes.find(|attribute| &*attribute.name.local == name).map(|found| &*found.value)
    }

    /// Whether this is one of its roles or classes.
    pub fn has(&self, attribute: &str, wanted: &str) -> bool {
        let words = self.get(attribute).into_iter().flat_map(str::split_ascii_whitespace);
        words.into_iter().any(|word| word.eq_ignore_ascii_case(wanted))
    }
}

/// One step on the way through the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    In(Id),
    /// There is nothing more in this part.
    Out(Id),
}

impl Tree {
    pub fn read(file: &str) -> Self {
        let opts = ParseOpts {
            // Then what is only for browsers without scripts is no text.
            tree_builder: TreeBuilderOpts { scripting_enabled: true, ..Default::default() },
            ..Default::default()
        };
        let mut parser = parse_document(Builder(RefCell::new(vec![Part::new(What::Other)])), opts);
        let start = Instant::now();
        let mut rest = file;
        while !rest.is_empty() && start.elapsed() < TIME {
            let (piece, left) = rest.split_at(rest.floor_char_boundary(PIECE.min(rest.len())));
            parser.process(piece.into());
            rest = left;
        }
        Self(parser.finish())
    }

    pub fn element(&self, id: Id) -> Option<&Element> {
        match &self.0[id].what {
            What::Element(element) => Some(element),
            _ => None,
        }
    }

    pub fn what(&self, id: Id) -> &What {
        &self.0[id].what
    }

    pub fn parent(&self, id: Id) -> Option<Id> {
        self.0[id].parent
    }

    pub fn children(&self, id: Id) -> impl Iterator<Item = Id> {
        std::iter::successors(self.0[id].first, |child| self.0[*child].after)
    }

    /// The first element for which this is so, anywhere in the page.
    pub fn find(&self, is_it: impl Fn(&Element) -> bool) -> Option<Id> {
        self.find_all(is_it).next()
    }

    pub fn find_all(&self, is_it: impl Fn(&Element) -> bool) -> impl Iterator<Item = Id> {
        self.walk(PAGE).filter_map(move |step| match step {
            Step::In(id) => self.element(id).filter(|element| is_it(element)).map(|_| id),
            Step::Out(_) => None,
        })
    }

    /// Goes through a part and everything in it.
    pub fn walk(&self, id: Id) -> Walk<'_> {
        Walk { tree: self, root: id, next: Some(Step::In(id)) }
    }
}

/// A way through a part of the page. It needs no more memory for a page with a million boxes, each
/// inside the one before.
pub struct Walk<'a> {
    tree: &'a Tree,
    root: Id,
    next: Option<Step>,
}

impl Walk<'_> {
    /// Leaves out what is in this part, if that was the last step.
    pub fn leave_out(&mut self, id: Id) {
        self.next = self.after(id);
    }

    fn after(&self, id: Id) -> Option<Step> {
        if id == self.root {
            return None;
        }
        let part = &self.tree.0[id];
        part.after.map(Step::In).or(part.parent.map(Step::Out))
    }
}

impl Iterator for Walk<'_> {
    type Item = Step;

    fn next(&mut self) -> Option<Step> {
        let step = self.next?;
        self.next = match step {
            Step::In(id) => Some(self.tree.0[id].first.map_or(Step::Out(id), Step::In)),
            Step::Out(id) => self.after(id),
        };
        Some(step)
    }
}

impl Part {
    fn new(what: What) -> Self {
        Self { what, parent: None, first: None, last: None, before: None, after: None }
    }
}

/// Puts the tree together while the file is read.
struct Builder(RefCell<Vec<Part>>);

/// What the parser holds on to.
#[derive(Clone)]
struct Handle {
    id: Id,
    /// Only elements have one.
    name: Option<Rc<QualName>>,
}

impl Builder {
    fn add(&self, what: What) -> Handle {
        let mut parts = self.0.borrow_mut();
        let name = match &what {
            What::Element(element) => Some(element.name.clone()),
            _ => None,
        };
        parts.push(Part::new(what));
        Handle { id: parts.len() - 1, name }
    }

    /// Puts something into `parent`, before `after` or at the end.
    fn put(&self, child: NodeOrText<Handle>, parent: Id, after: Option<Id>) {
        let child = match child {
            NodeOrText::AppendNode(child) => {
                self.take_out(child.id);
                child.id
            }
            NodeOrText::AppendText(text) => {
                let mut parts = self.0.borrow_mut();
                let before = after.map_or(parts[parent].last, |after| parts[after].before);
                if let Some(What::Text(known)) = before.map(|before| &mut parts[before].what) {
                    return known.push_str(&text);
                }
                drop(parts);
                self.add(What::Text(text.into())).id
            }
        };
        let mut parts = self.0.borrow_mut();
        let before = after.map_or(parts[parent].last, |after| parts[after].before);
        parts[child].parent = Some(parent);
        (parts[child].before, parts[child].after) = (before, after);
        match before {
            Some(before) => parts[before].after = Some(child),
            None => parts[parent].first = Some(child),
        }
        match after {
            Some(after) => parts[after].before = Some(child),
            None => parts[parent].last = Some(child),
        }
    }

    fn take_out(&self, id: Id) {
        let mut parts = self.0.borrow_mut();
        let Some(parent) = parts[id].parent.take() else { return };
        let (before, after) = (parts[id].before.take(), parts[id].after.take());
        match before {
            Some(before) => parts[before].after = after,
            None => parts[parent].first = after,
        }
        match after {
            Some(after) => parts[after].before = before,
            None => parts[parent].last = before,
        }
    }
}

impl TreeSink for Builder {
    type ElemName<'a> = &'a QualName;
    type Handle = Handle;
    type Output = Vec<Part>;

    fn finish(self) -> Vec<Part> {
        self.0.into_inner()
    }

    fn parse_error(&self, _: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        Handle { id: PAGE, name: None }
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> &'a QualName {
        target.name.as_deref().expect("the parser asks only about elements")
    }

    fn create_element(
        &self,
        name: QualName,
        attributes: Vec<Attribute>,
        _: ElementFlags,
    ) -> Handle {
        self.add(What::Element(Element { name: Rc::new(name), attributes }))
    }

    fn create_comment(&self, _: StrTendril) -> Handle {
        self.add(What::Other)
    }

    fn create_pi(&self, _: StrTendril, _: StrTendril) -> Handle {
        self.add(What::Other)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        self.put(child, parent.id, None);
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        before: &Handle,
        child: NodeOrText<Handle>,
    ) {
        let has_parent = self.0.borrow()[element.id].parent.is_some();
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(before, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    /// What is in a template never shows, so it stays outside of the page.
    fn get_template_contents(&self, _: &Handle) -> Handle {
        self.add(What::Other)
    }

    fn same_node(&self, one: &Handle, other: &Handle) -> bool {
        one.id == other.id
    }

    fn set_quirks_mode(&self, _: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Handle, child: NodeOrText<Handle>) {
        let parent = self.0.borrow()[sibling.id].parent;
        if let Some(parent) = parent {
            self.put(child, parent, Some(sibling.id));
        }
    }

    fn add_attrs_if_missing(&self, target: &Handle, attributes: Vec<Attribute>) {
        if let What::Element(element) = &mut self.0.borrow_mut()[target.id].what {
            for attribute in attributes {
                if element.attributes.iter().all(|known| known.name != attribute.name) {
                    element.attributes.push(attribute);
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &Handle) {
        self.take_out(target.id);
    }

    fn reparent_children(&self, from: &Handle, to: &Handle) {
        loop {
            let child = self.0.borrow()[from.id].first;
            let Some(id) = child else { return };
            self.put(NodeOrText::AppendNode(Handle { id, name: None }), to.id, None);
        }
    }
}
