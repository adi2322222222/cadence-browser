/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::ffi::{CStr, CString};
use std::ops::ControlFlow;
use std::ptr::NonNull;
use std::sync::LazyLock;

use cssparser::{Parser, SourceLocation};
use dom_struct::dom_struct;
use js::context::JSContext;
use js::conversions::{
    ConversionResult, FromJSValConvertible, ToJSValConvertible, jsstr_to_string,
};
use js::gc::{HandleValue, RootedVec};
use js::jsapi::{Heap, JS_GetPropertyById, JSITER_OWNONLY, JSObject};
use js::jsval::{ObjectValue, UndefinedValue};
use js::rust::{
    ForOfIterationFailure, HandleObject, IdVector, IntoHandle, IntoMutableHandle, for_of,
};
use rustc_hash::FxHashMap;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::KeyframeEffectBinding::{
    BaseKeyframe, CompositeOperation, CompositeOperationOrAuto,
};
use script_bindings::codegen::GenericBindings::AnimationEffectBinding::{
    EffectTiming, OptionalEffectTiming,
};
use script_bindings::codegen::GenericBindings::WindowBinding::WindowMethods;
use script_bindings::codegen::GenericUnionTypes::{
    UnrestrictedDoubleOrKeyframeEffectOptions, UnrestrictedDoubleOrString,
};
use servo_arc::Arc as ServoArc;
use script_bindings::conversions::StringificationBehavior;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::inheritance::Castable;
use script_bindings::js::{
    GetPropertyKeys, JS_DefineProperty, JS_IdToValue, JS_NewObject, PropertyFlags,
};
use script_bindings::num::Finite;
use script_bindings::reflector::reflect_dom_object_with_proto;
use script_bindings::root::DomRoot;
use script_bindings::str::DOMString;
use style::parser::ParserContext;
use style::properties::generated::PropertyDeclaration;
use style::properties::{
    Importance, LonghandId, NonCustomPropertyId, PropertyDeclarationBlock, PropertyId,
    SourcePropertyDeclaration,
};
use style::parser::Parse;
use style::properties::longhands::animation_composition;
use style::properties::longhands::animation_composition::computed_value::single_value::T as AnimationComposition;
use style::properties::longhands::animation_timing_function;
use style::selector_parser::PseudoElement;
use style::stylesheets::CssRuleType;
use style::stylesheets::keyframes_rule::{
    Keyframe as StyleKeyframe, KeyframePercentage, KeyframeSelectors, KeyframesAnimation,
};
use style::values::generics::easing::TimingKeyword;
use style::values::specified::TimingFunction;
use style_traits::{CssWriter, ParsingMode, ToCss};

use crate::css::css::parser_context_for_document;
use crate::dom::Document;
use crate::dom::animationeffect::AnimationEffect;
use crate::dom::bindings::codegen::Bindings::KeyframeEffectBinding::{
    BaseComputedKeyframe, KeyframeEffectMethods,
};
use crate::dom::bindings::root::MutNullableDom;
use script_bindings::utils::get_dictionary_property;
use crate::dom::node::NodeTraits;
use crate::dom::element::Element;
use crate::dom::window::Window;

/// <https://drafts.csswg.org/web-animations-1/#keyframeeffect>
#[dom_struct]
pub(crate) struct KeyframeEffect {
    animationeffect: AnimationEffect,

    /// <https://drafts.csswg.org/web-animations-1/#effect-target-target-element>
    // FIXME: Store a target pseudo-selector
    // to fully match the concept of the effect target
    //
    // https://drafts.csswg.org/web-animations-1/#effect-target-target-pseudo-selector
    // https://drafts.csswg.org/web-animations-1/#keyframe-effect-effect-target.
    target_element: MutNullableDom<Element>,

    /// <https://drafts.csswg.org/web-animations-1/#keyframe>
    keyframes: DomRefCell<Vec<Keyframe>>,

    /// Hedgewren patch 29: the same keyframes in the form in which the style needs them.
    #[no_trace]
    #[ignore_malloc_size_of = "Arc is hard"]
    for_style: DomRefCell<Option<ServoArc<KeyframesAnimation>>>,

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-pseudoelement>
    #[no_trace]
    pseudo_element: Cell<Option<PseudoElement>>,

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-composite>
    composite: Cell<CompositeOperation>,
}

impl KeyframeEffect {
    pub(crate) fn new_inherited(window: &Window) -> Self {
        Self {
            animationeffect: AnimationEffect::new_inherited(window),
            target_element: Default::default(),
            keyframes: Default::default(),
            for_style: Default::default(),
            pseudo_element: Cell::new(None),
            composite: Cell::new(CompositeOperation::Replace),
        }
    }

    pub(crate) fn target(&self) -> Option<DomRoot<Element>> {
        self.target_element.get()
    }

    pub(crate) fn pseudo_element(&self) -> Option<PseudoElement> {
        self.pseudo_element.get()
    }

    pub(crate) fn composition(&self) -> AnimationComposition {
        match self.composite.get() {
            CompositeOperation::Replace => AnimationComposition::Replace,
            CompositeOperation::Add => AnimationComposition::Add,
            CompositeOperation::Accumulate => AnimationComposition::Accumulate,
        }
    }

    /// Hedgewren patch 29: the names of all properties that this effect changes.
    pub(crate) fn property_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for declaration in self
            .keyframes
            .borrow()
            .iter()
            .flat_map(|keyframe| &keyframe.declarations)
        {
            for longhand in declaration.block.declarations() {
                let name = longhand.id().name().into_owned();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }

    /// Hedgewren patch 29: the keyframes, sorted and with a place for each of them.
    pub(crate) fn keyframes_for_style(&self) -> ServoArc<KeyframesAnimation> {
        if let Some(keyframes) = &*self.for_style.borrow() {
            return keyframes.clone();
        }
        let window = self.upcast::<AnimationEffect>().window();
        let document = self
            .target()
            .map_or_else(|| window.Document(), |target| target.owner_document());
        let lock = document.style_shared_author_lock();
        let keyframes = self.keyframes.borrow();
        let offsets = computed_offsets(&keyframes);
        let steps: Vec<_> = keyframes
            .iter()
            .zip(offsets)
            .map(|(keyframe, offset)| {
                let mut block = PropertyDeclarationBlock::new();
                for declaration in &keyframe.declarations {
                    for longhand in declaration.block.declarations() {
                        block.push(longhand.clone(), Importance::Normal);
                    }
                }
                block.push(
                    PropertyDeclaration::AnimationTimingFunction(
                        animation_timing_function::SpecifiedValue(
                            vec![keyframe.easing.clone()].into(),
                        ),
                    ),
                    Importance::Normal,
                );
                let composition = match keyframe.composite {
                    CompositeOperationOrAuto::Auto => None,
                    CompositeOperationOrAuto::Replace => Some(AnimationComposition::Replace),
                    CompositeOperationOrAuto::Add => Some(AnimationComposition::Add),
                    CompositeOperationOrAuto::Accumulate => Some(AnimationComposition::Accumulate),
                };
                if let Some(composition) = composition {
                    block.push(
                        PropertyDeclaration::AnimationComposition(
                            animation_composition::SpecifiedValue(vec![composition].into()),
                        ),
                        Importance::Normal,
                    );
                }
                ServoArc::new(lock.wrap(StyleKeyframe {
                    selector: KeyframeSelectors::new_for_unit_testing(vec![KeyframePercentage(
                        offset as f32,
                    )]),
                    block: ServoArc::new(lock.wrap(block)),
                    source_location: SourceLocation { line: 0, column: 0 },
                }))
            })
            .collect();
        let keyframes = ServoArc::new(KeyframesAnimation::from_keyframes(
            &steps,
            None,
            &lock.read(),
        ));
        *self.for_style.borrow_mut() = Some(keyframes.clone());
        keyframes
    }

    fn new_with_proto(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        reflect_dom_object_with_proto(cx, Box::new(Self::new_inherited(window)), window, proto)
    }

    pub(crate) fn new(cx: &mut JSContext, window: &Window) -> DomRoot<Self> {
        Self::new_with_proto(cx, window, None)
    }
}

impl KeyframeEffectMethods<crate::DomTypeHolder> for KeyframeEffect {
    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-keyframeeffect>
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        _: Option<HandleObject>,
        target: Option<&Element>,
        keyframes: *mut JSObject,
        options: UnrestrictedDoubleOrKeyframeEffectOptions,
    ) -> Fallible<DomRoot<KeyframeEffect>> {
        // Step 1. Create a new KeyframeEffect object, effect.
        let effect = KeyframeEffect::new(cx, window);

        // Step 2. Set the target element of effect to target.
        effect.target_element.set(target);

        // Step 4. Let timing input be the result corresponding to the first matching
        // condition below:
        let mut timing = EffectTiming::empty();
        match options {
            UnrestrictedDoubleOrKeyframeEffectOptions::UnrestrictedDouble(duration) => {
                timing.duration = UnrestrictedDoubleOrString::UnrestrictedDouble(duration);
            },
            UnrestrictedDoubleOrKeyframeEffectOptions::KeyframeEffectOptions(options) => {
                // Step 3. Set the target pseudo-selector to the result corresponding to
                // the first matching condition below:
                if let Some(name) = &options.pseudoElement {
                    let name = name.str();
                    effect
                        .pseudo_element
                        .set(match name.trim_start_matches(':') {
                            "before" => Some(PseudoElement::Before),
                            "after" => Some(PseudoElement::After),
                            _ => {
                                return Err(Error::Syntax(None));
                            },
                        });
                }
                // Step 6. If options is a KeyframeEffectOptions object, assign the composite
                // property of effect to the corresponding value from options.
                effect.composite.set(options.composite);
                timing = options.parent;
            },
        }

        // Step 5. Call the procedure to update the timing properties of an animation effect of
        // effect from timing input.
        // If that procedure causes an exception to be thrown, propagate the exception and abort this procedure.
        effect
            .upcast::<AnimationEffect>()
            .update_the_timing_properties(&OptionalEffectTiming {
                delay: Some(timing.delay),
                direction: Some(timing.direction),
                duration: Some(timing.duration),
                easing: Some(timing.easing),
                endDelay: Some(timing.endDelay),
                fill: Some(timing.fill),
                iterationStart: Some(timing.iterationStart),
                iterations: Some(timing.iterations),
            })?;

        // Step 7. Initialize the set of keyframes by performing the procedure defined for setKeyframes()
        // passing keyframes as the input.
        effect.SetKeyframes(cx, keyframes)?;

        Ok(effect)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-target>
    fn GetTarget(&self) -> Option<DomRoot<Element>> {
        self.target()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-pseudoelement>
    fn GetPseudoElement(&self) -> Option<DOMString> {
        self.pseudo_element().map(|pseudo_element| {
            DOMString::from_static(match pseudo_element {
                PseudoElement::Before => "::before",
                _ => "::after",
            })
        })
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-composite>
    fn Composite(&self) -> CompositeOperation {
        self.composite.get()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-getkeyframes>
    fn GetKeyframes(
        &self,
        cx: &mut JSContext,
        result: &mut RootedVec<'_, Box<Heap<*mut JSObject>>>,
    ) -> Fallible<()> {
        let window = self.upcast::<AnimationEffect>().window();

        // Step 1. Let result be an empty sequence of objects.
        debug_assert!(result.is_empty());

        // Step 2. Let keyframes be one of the following:
        // If this keyframe effect is associated with a CSSAnimation, and its keyframes have not been replaced
        // by a successful call to setKeyframes(),
        // the computed keyframes for this keyframe effect.
        // Otherwise,
        // the result of applying the procedure compute missing keyframe offsets to the keyframes for this keyframe effect.
        let keyframes = self.keyframes.borrow();
        let offsets = computed_offsets(&keyframes);

        // Step 3. For each keyframe in keyframes perform the following steps:
        for (keyframe, offset) in keyframes.iter().zip(offsets) {
            // Step 3.1 Initialize a dictionary object, output keyframe, using the following definition:
            // TODO Step 3.2 Set the offset, computedOffset, easing, and composite members of output keyframe
            // to the respective keyframe offset, computed keyframe offset, keyframe-specific easing function,
            // and keyframe-specific composite operation values of keyframe.
            let base_keyframe = BaseComputedKeyframe {
                composite: keyframe.composite,
                offset: keyframe.offset,
                computedOffset: Some(Finite::wrap(offset)),
                easing: keyframe.easing.to_css_string().into(),
            };
            rooted!(&in(cx) let mut output_keyframe = JS_NewObject(cx, None));
            base_keyframe.to_jsobject(cx, output_keyframe.handle_mut());

            // Step 3.3 For each animation property-value pair declaration in keyframe, perform the following steps:
            for property_value_pair in &keyframe.declarations {
                debug_assert!(property_value_pair.property_id.is_animatable());

                // Step 3.3.1 Let property name be the result of applying the animation property name to IDL attribute
                // name algorithm to the property name of declaration.
                let mut property_name = String::new();
                let mut writer = CssWriter::new(&mut property_name);
                if property_value_pair.property_id.to_css(&mut writer).is_err() {
                    continue;
                }
                let property_name = animation_property_name_to_idl_attribute_name(&property_name);

                // Step 3.3.2 Let IDL value be the result of serializing the property value of declaration
                // by passing declaration to the algorithm to serialize a CSS value [CSSOM].
                let mut value_string = String::new();
                let is_single_value_value_to_css = {
                    let mut layout = window.layout_mut();
                    property_value_pair.block.single_value_to_css(
                        &property_value_pair.property_id,
                        &mut value_string,
                        None,
                        layout.stylist_mut(),
                    )
                };
                if is_single_value_value_to_css.is_err() {
                    continue;
                }

                // Step 3.3.3 Let value be the result of converting IDL value to an ECMAScript String value.
                rooted!(&in(cx) let mut value = UndefinedValue());
                value_string.to_jsval(cx, value.handle_mut());

                // Step 3.3.4 Call the [[DefineOwnProperty]] internal method on output keyframe with property
                // name property name, Property Descriptor { [[Writable]]: true, [[Enumerable]]: true, [[Configurable]]:
                // true, [[Value]]: value } and Boolean flag false.
                let Ok(property_name) = CString::new(property_name) else {
                    continue;
                };

                let success = JS_DefineProperty(
                    cx,
                    output_keyframe.handle(),
                    &property_name,
                    value.handle(),
                    PropertyFlags::ENUMERABLE |
                        PropertyFlags::WRITABLE |
                        PropertyFlags::CONFIGURABLE,
                );
                if !success {
                    if cfg!(debug_assertions) {
                        unreachable!("Setting a property on output_keyframe should never fail");
                    }
                    return Err(Error::Operation(None));
                }
            }

            // Step 3.4 Append output keyframe to result.
            result.push(Heap::boxed(output_keyframe.get()))
        }

        // Step 4. Return result.
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-setkeyframes>
    fn SetKeyframes(&self, cx: &mut JSContext, keyframes: *mut JSObject) -> ErrorResult {
        // > This effect’s set of keyframes is replaced with the result of performing the procedure to
        // > process a keyframes argument. If that procedure throws an exception, this effect’s
        // > keyframes are not modified.
        let document = self.upcast::<AnimationEffect>().window().Document();
        let keyframes = process_a_keyframes_argument(cx, &document, keyframes)?;
        *self.keyframes.safe_borrow_mut(cx.no_gc()) = keyframes;
        *self.for_style.borrow_mut() = None;
        if let Some(animation) = self.upcast::<AnimationEffect>().animation() {
            animation.effect_changed();
        }
        Ok(())
    }
}

/// <https://drafts.csswg.org/web-animations-1/#compute-missing-keyframe-offsets>
fn computed_offsets(keyframes: &[Keyframe]) -> Vec<f64> {
    let mut offsets: Vec<Option<f64>> = keyframes
        .iter()
        .map(|keyframe| keyframe.offset.map(|offset| *offset))
        .collect();
    let count = offsets.len();
    if count > 1 && offsets[0].is_none() {
        offsets[0] = Some(0.);
    }
    if let Some(last) = offsets.last_mut() &&
        last.is_none()
    {
        *last = Some(1.);
    }
    let mut computed: Vec<f64> = Vec::with_capacity(count);
    for index in 0..count {
        let offset = offsets[index].unwrap_or_else(|| {
            // The ones without an offset share the way to the next one that has one.
            let before = computed.last().copied().unwrap_or_default();
            let (steps, after) = offsets[index..]
                .iter()
                .enumerate()
                .find_map(|(steps, offset)| Some((steps, (*offset)?)))
                .unwrap_or((1, 1.));
            before + (after - before) / (steps as f64 + 1.)
        });
        computed.push(offset);
    }
    computed
}

/// <https://drafts.csswg.org/web-animations-1/#process-a-keyframes-argument>
fn process_a_keyframes_argument(
    cx: &mut JSContext,
    document: &Document,
    keyframes: *mut JSObject,
) -> Fallible<Vec<Keyframe>> {
    // Step 1. If object is null, return an empty sequence of keyframes.
    if keyframes.is_null() {
        return Ok(Vec::new());
    }

    // Step 2. Let processed keyframes be an empty sequence of keyframes.

    // Step 3. Let method be the result of GetMethod(object, @@iterator).
    // Step 4. Check the completion record of method.
    // Step 5. Perform the steps corresponding to the first matching condition below:
    rooted!(&in(cx) let iterable = ObjectValue(keyframes));
    let mut keyframes = Vec::new();
    let result = for_of(cx, iterable.handle(), |cx, iterator_element| {
        // Step 5.3.4 Let nextItem be IteratorValue(next).
        // Step 5.3.5 Check the completion record of nextItem.
        // Note: This happens inside the "for_of" call.

        // Step 5.3.6 If Type(nextItem) is not Undefined, Null or Object, then throw a TypeError
        // and abort these steps.
        if !iterator_element.is_null_or_undefined() && !iterator_element.is_object() {
            return Err(ForOfIterationFailure::Other(Error::Type(
                c"Keyframe must be an object, null or undefined".to_owned(),
            )));
        }

        // Step 5.3.7 Append to processed keyframes the result of running the procedure to process a
        // keyframe-like object passing nextItem as the keyframe input with the allow lists flag set to false.
        keyframes.push(process_a_keyframe_like_object(
            cx,
            document,
            iterator_element,
        )?);

        Ok(ControlFlow::Continue(()))
    });
    let keyframes = match result {
        Ok(()) => keyframes,
        Err(ForOfIterationFailure::ValueIsNotIterable) => {
            rooted!(&in(cx) let object = iterable.to_object());
            process_lists_of_values(cx, document, object.handle())?
        },
        Err(ForOfIterationFailure::JSFailed) => return Err(Error::JSFailed),
        Err(ForOfIterationFailure::Other(error)) => return Err(error),
    };

    // Step 6 and 7. The offsets have to be in order and between 0 and 1.
    let mut before = 0.;
    for offset in keyframes.iter().filter_map(|keyframe| keyframe.offset) {
        if *offset < before || *offset > 1. {
            return Err(Error::Type(
                c"Offsets of keyframes must be between 0 and 1 and in order".to_owned(),
            ));
        }
        before = *offset;
    }
    Ok(keyframes)
}

/// Hedgewren patch 29: keyframes as one object with a list for each property, such as
/// `{ opacity: [0, 1] }`.
///
/// <https://drafts.csswg.org/web-animations-1/#process-a-keyframes-argument>, step 5, "Otherwise"
fn process_lists_of_values(
    cx: &mut JSContext,
    document: &Document,
    object: HandleObject,
) -> Fallible<Vec<Keyframe>> {
    let urlextradata = document.url().into_url().into();
    let mut parser_context = parser_context_for_document(
        document,
        CssRuleType::Style,
        ParsingMode::DEFAULT,
        &urlextradata,
    );
    let mut keyframes: Vec<(f64, Keyframe)> = Vec::new();
    for (property, values) in get_property_values(cx, object, true)? {
        let count = values.len();
        for (index, value) in values.into_iter().enumerate() {
            let offset = if count == 1 {
                1.
            } else {
                index as f64 / (count - 1) as f64
            };
            let place = match keyframes.iter().position(|(other, _)| *other == offset) {
                Some(place) => place,
                None => {
                    keyframes.push((offset, Keyframe::empty()));
                    keyframes.len() - 1
                },
            };
            keyframes[place]
                .1
                .declarations
                .extend(parse_single_property_declaration(
                    property.clone(),
                    &value.str(),
                    &mut parser_context,
                ));
        }
    }
    keyframes.sort_by(|(one, _), (other, _)| one.total_cmp(other));

    let given_offsets = get_list(cx, object, c"offset")?;
    let mut easings = Vec::new();
    for easing in get_list(cx, object, c"easing")? {
        easings.push(parse_easing(&easing.str(), &parser_context)?);
    }
    let composites = get_list(cx, object, c"composite")?;
    Ok(keyframes
        .into_iter()
        .enumerate()
        .map(|(index, (computed, mut keyframe))| {
            keyframe.offset = match given_offsets.get(index) {
                Some(offset) => offset.str().parse().ok().and_then(Finite::new),
                // Properties with lists of different lengths have places of their own.
                None => Finite::new(computed),
            };
            if !easings.is_empty() {
                keyframe.easing = easings[index % easings.len()].clone();
            }
            if !composites.is_empty() {
                keyframe.composite = match &*composites[index % composites.len()].str() {
                    "add" => CompositeOperationOrAuto::Add,
                    "accumulate" => CompositeOperationOrAuto::Accumulate,
                    "replace" => CompositeOperationOrAuto::Replace,
                    _ => CompositeOperationOrAuto::Auto,
                };
            }
            keyframe
        })
        .collect())
}

fn parse_easing(value: &str, parser_context: &ParserContext<'_>) -> Fallible<TimingFunction> {
    let mut parser = Parser::new(value);
    parser
        .parse_entirely(|parser| TimingFunction::parse(parser_context, parser))
        .map_err(|_| Error::Type(c"\"easing\" is not a valid timing function".to_owned()))
}

/// One or more values of a property of an object.
fn get_list(cx: &mut JSContext, object: HandleObject, name: &CStr) -> Fallible<Vec<DOMString>> {
    rooted!(&in(cx) let mut value = UndefinedValue());
    if !get_dictionary_property(cx, object, name, value.handle_mut())
        .map_err(|_| Error::JSFailed)?
    {
        return Ok(Vec::new());
    }
    if value.is_undefined() {
        return Ok(Vec::new());
    }
    to_strings(cx, value.handle(), true)
}

fn to_strings(
    cx: &mut JSContext,
    value: HandleValue,
    allow_lists: bool,
) -> Fallible<Vec<DOMString>> {
    if allow_lists && value.is_object() {
        let mut values = Vec::new();
        match for_of(cx, value, |cx, value| {
            values.push(to_string(cx, value)?);
            Ok(ControlFlow::Continue(()))
        }) {
            Ok(()) => return Ok(values),
            Err(ForOfIterationFailure::ValueIsNotIterable) => {},
            Err(ForOfIterationFailure::JSFailed) => return Err(Error::JSFailed),
            Err(ForOfIterationFailure::Other(error)) => return Err(error),
        }
    }
    Ok(vec![to_string(cx, value)?])
}

fn to_string(cx: &mut JSContext, value: HandleValue) -> Fallible<DOMString> {
    match DOMString::from_jsval(cx, value, StringificationBehavior::Default) {
        Ok(ConversionResult::Success(value)) => Ok(value),
        Ok(ConversionResult::Failure(message)) => Err(Error::Operation(
            message.to_str().ok().map(|message| message.to_owned()),
        )),
        Err(_) => Err(Error::JSFailed),
    }
}

/// <https://drafts.csswg.org/web-animations-1/#keyframe>
#[derive(JSTraceable, MallocSizeOf)]
struct Keyframe {
    offset: Option<Finite<f64>>,
    #[no_trace]
    easing: TimingFunction,
    composite: CompositeOperationOrAuto,
    declarations: Vec<KeyframePropertyDeclaration>,
}

impl Keyframe {
    fn empty() -> Self {
        Self {
            offset: None,
            easing: TimingFunction::Keyword(TimingKeyword::Linear),
            composite: CompositeOperationOrAuto::Auto,
            declarations: Vec::new(),
        }
    }
}

#[derive(JSTraceable, MallocSizeOf)]
struct KeyframePropertyDeclaration {
    #[no_trace]
    property_id: PropertyId,
    /// The block is known to only contain declarations for `property_id`. There might
    /// be more than one value if `property_id` is a shorthand.
    #[no_trace]
    block: PropertyDeclarationBlock,
}

/// <https://drafts.csswg.org/web-animations-1/#process-a-keyframe-like-object>
fn process_a_keyframe_like_object(
    cx: &mut JSContext,
    document: &Document,
    keyframe_input: HandleValue,
) -> Fallible<Keyframe> {
    // Step 1. Run the procedure to convert an ECMAScript value to a dictionary type [WEBIDL] with keyframe input
    // as the ECMAScript value, and the dictionary type depending on the value of the allow lists flag as follows:
    // If allow lists is true,
    // Use the following dictionary type:
    //
    // dictionary BasePropertyIndexedKeyframe {
    //   (double? or sequence<double?>)                         offset = [];
    //   (DOMString or sequence<DOMString>)                     easing = [];
    //   (CompositeOperationOrAuto or sequence<CompositeOperationOrAuto>) composite = [];
    // };
    //
    // Otherwise,
    //     Use the following dictionary type:
    //
    //     dictionary BaseKeyframe {
    //       double?                  offset = null;
    //       DOMString                easing = "linear";
    //       CompositeOperationOrAuto composite = "auto";
    //     };
    //
    // Store the result of this procedure as keyframe output.
    //
    // Note: 'allow lists' is currently never true.
    // Use the following dictionary type:
    let Ok(keyframe_output) = BaseKeyframe::from_jsval(cx, keyframe_input, ()) else {
        return Err(Error::JSFailed);
    };
    let ConversionResult::Success(keyframe_output) = keyframe_output else {
        return Err(Error::Operation(None));
    };
    let urlextradata = document.url().into_url().into();
    let mut parser_context = parser_context_for_document(
        document,
        CssRuleType::Style,
        ParsingMode::DEFAULT,
        &urlextradata,
    );
    let mut keyframe_output = Keyframe {
        offset: keyframe_output.offset,
        easing: parse_easing(&keyframe_output.easing.str(), &parser_context)?,
        composite: keyframe_output.composite,
        declarations: Vec::new(),
    };

    // Step 2. If keyframe input is null or undefined, return keyframe output.
    if keyframe_input.is_null_or_undefined() {
        return Ok(keyframe_output);
    }

    // From Step 3 onwards our implementation diverges from the specification. The spec
    // wants us to build a list of animatable CSS properties and a list of properties on
    // the object, then compute the union between the two.
    //
    // Instead, we iterate over all properties on the object and then check if they correspond
    // to an animatable property.
    rooted!(&in(cx) let object = keyframe_input.to_object());

    // Steps 2 - 6 are in get_property_declarations
    keyframe_output.declarations =
        get_property_values(cx, object.handle(), false)?
            .into_iter()
            .filter_map(|(property, values)| {
                parse_single_property_declaration(
                    property,
                    &values.first()?.str(),
                    &mut parser_context,
                )
            })
            .collect();

    // Step 7. Return keyframe output.
    Ok(keyframe_output)
}

/// Implements Step 2-6 of  <https://drafts.csswg.org/web-animations-1/#process-a-keyframe-like-object>.
#[expect(unsafe_code)]
///
/// Hedgewren patch 29: gives the values as texts, and more than one for each property if the
/// `allow lists` flag is set.
fn get_property_values(
    cx: &mut JSContext,
    object: HandleObject,
    allow_lists: bool,
) -> Fallible<Vec<(PropertyId, Vec<DOMString>)>> {
    // The spec tells us to iterate over all animatable properties and see if they're defined
    // on the object. Instead we can iterate over the own properties of the object and see
    // if they're animated properties, that's easier.
    let mut ids = IdVector::new(cx);
    if !GetPropertyKeys(cx, object, JSITER_OWNONLY, ids.handle_mut()) {
        return Ok(Vec::new());
    }

    let mut declarations = Vec::with_capacity(ids.len());
    for id in ids.iter() {
        rooted!(&in(cx) let id = *id);

        // See if the id for the current property on the object represents a animatable CSS property.
        if !id.is_string() {
            continue;
        }
        rooted!(&in(cx) let mut key_value = UndefinedValue());
        if !JS_IdToValue(cx, id.handle().get(), key_value.handle_mut()) {
            continue;
        }
        rooted!(&in(cx) let js_string = key_value.to_string());
        let Some(js_string) = NonNull::new(js_string.get()) else {
            continue;
        };
        let property_name = unsafe { jsstr_to_string(cx, js_string) };

        let Some(property_id) = lookup_css_property_by_idl_attribute_name(&property_name) else {
            continue;
        };

        // Step 6.1 Let raw value be the result of calling the [[Get]] internal method on keyframe input,
        // with property name as the property key and keyframe input as the receiver.
        // Step 6.2 Check the completion record of raw value.
        rooted!(&in(cx) let mut property_value = UndefinedValue());
        if !unsafe {
            JS_GetPropertyById(
                cx.raw_cx(),
                object.into_handle(),
                id.handle().into_handle(),
                property_value.handle_mut().into_handle_mut(),
            )
        } {
            continue;
        }

        // Step 6.3 Convert raw value to a DOMString or to a sequence of DOMStrings property values as follows:
        // If allow lists is true, [..] (Note: We don't implement "allow lists")
        // Otherwise,
        // let property values be the result of converting raw value to a DOMString using the procedure
        // for converting an ECMAScript value to a DOMString [WEBIDL].
        let property_values = to_strings(cx, property_value.handle(), allow_lists)?;
        declarations.push((property_id, property_values));
    }

    Ok(declarations)
}

/// Parses `input` as a value for `property`, returning `None` on failure.
fn parse_single_property_declaration(
    property: PropertyId,
    input: &str,
    parser_context: &mut ParserContext<'_>,
) -> Option<KeyframePropertyDeclaration> {
    let mut declaration = SourcePropertyDeclaration::default();
    let mut parser = Parser::new(input);

    // TODO: Consider reporting parse errors somewhere useful, like the devtools console.
    parser
        .parse_entirely(|parser| {
            PropertyDeclaration::parse_into(
                &mut declaration,
                property.clone(),
                parser_context,
                parser,
            )
        })
        .ok()?;

    let mut block = PropertyDeclarationBlock::new();
    block.extend(declaration.drain(), Importance::Normal);

    Some(KeyframePropertyDeclaration {
        property_id: property,
        block,
    })
}

/// This is the inverse of <https://drafts.csswg.org/web-animations-1/#animation-property-name-to-idl-attribute-name>.
fn lookup_css_property_by_idl_attribute_name(attribute_name: &str) -> Option<PropertyId> {
    // Step 1. If property follows the <custom-property-name> production, return property.
    if attribute_name.starts_with("--") {
        return PropertyId::parse_enabled_for_all_content(attribute_name).ok();
    }

    // Step 2. If property refers to the CSS float property, return the string "cssFloat".
    if attribute_name == "cssFloat" {
        return Some(PropertyId::NonCustom(LonghandId::Float.into()));
    }

    // Step 3. If property refers to the CSS offset property, return the string "cssOffset".
    // NOTE: "offset" is not supported yet.

    // Step 4. Otherwise, return the result of applying the CSS property to IDL attribute algorithm
    // [CSSOM] to property.
    static IDL_ATTRIBUTE_TO_ANIMATED_PROPERTY_LOOKUP_TABLE: LazyLock<
        FxHashMap<String, NonCustomPropertyId>,
    > = LazyLock::new(|| {
        log::debug!("Initializing map from IDL attribute names to CSS properties");

        NonCustomPropertyId::iter()
            .filter(|non_custom_property| non_custom_property.is_animatable())
            .filter(|non_custom_property| {
                non_custom_property
                    .to_property_id()
                    .enabled_for_all_content()
            })
            .map(|non_custom_property| {
                let idl_attribute_name =
                    animation_property_name_to_idl_attribute_name(non_custom_property.name());
                (idl_attribute_name, non_custom_property)
            })
            .collect()
    });
    IDL_ATTRIBUTE_TO_ANIMATED_PROPERTY_LOOKUP_TABLE
        .get(attribute_name)
        .copied()
        .map(PropertyId::NonCustom)
}

/// <https://drafts.csswg.org/web-animations-1/#animation-property-name-to-idl-attribute-name>
///
/// # Panics
/// Panics when the property name is empty or consists only of `-` characters.
/// In general it is assumed that `property_name` is a CSS property.
fn animation_property_name_to_idl_attribute_name(property_name: &str) -> String {
    let mut idl_attribute_name = String::with_capacity(property_name.len());

    let mut chunks = property_name.split('-');
    let Some(first_chunk) = chunks.next() else {
        unreachable!("CSS property name should not consist only of dashes");
    };
    idl_attribute_name.push_str(first_chunk);
    for chunk in chunks {
        let mut characters = chunk.chars();
        let Some(to_capitalize) = characters.next() else {
            continue;
        };
        idl_attribute_name.push(to_capitalize.to_ascii_uppercase());
        idl_attribute_name.push_str(characters.as_str());
    }

    idl_attribute_name
}
