//! What the engine asks for before its turn.
//!
//! While a script holds up a page, the engine already asks for what comes after it. It prepares
//! these requests before it knows the policies of the page, so they would go out although the
//! website forbids them. The network sees the policies of every page when it arrives, so it notes
//! them here, and the gate adds them to these requests.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use content_security_policy::{CspList, PolicyDisposition, PolicySource};
use headers::HeaderMapExt;
use http::header::{
    CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY, HeaderMap, HeaderName,
};
use net_traits::ReferrerPolicy;
use net_traits::policy_container::{PolicyContainer, RequestPolicyContainer};
use net_traits::request::{Request, RequestBuilder};
use net_traits::response::Response;
use servo_base::id::PipelineId;

/// Only pages that are just arriving matter, so this is plenty.
const MOST_PAGES: usize = 1_000;

static PAGES: Mutex<VecDeque<(PipelineId, Arc<PolicyContainer>)>> = Mutex::new(VecDeque::new());

/// Notes the policies of a page that arrives.
pub(crate) fn note(request: &Request, response: &Response) {
    // Other pages, such as `data:` ones, can have policies from somewhere else.
    if !matches!(request.current_url().scheme(), "http" | "https") {
        return;
    }
    let Some(page) = request.pipeline_id else { return };
    let sent = &response.actual_response().headers;
    let policies = PolicyContainer {
        csp_list: Some(policies(sent)).filter(|list| !list.0.is_empty()),
        embedder_policy: Default::default(),
        referrer_policy: sent.typed_get::<headers::ReferrerPolicy>().into(),
    };
    let mut pages = PAGES.lock().unwrap_or_else(PoisonError::into_inner);
    pages.retain(|(other, _)| *other != page);
    pages.push_back((page, Arc::new(policies)));
    if pages.len() > MOST_PAGES {
        pages.pop_front();
    }
}

/// Adds the policies of its page to such a request. Nothing happens to the page without it, so it
/// ends here if nobody knows them.
pub(crate) fn add_policies(request: &mut RequestBuilder) -> bool {
    let pages = PAGES.lock().unwrap_or_else(PoisonError::into_inner);
    let known = pages.iter().rev().find(|(page, _)| Some(*page) == request.pipeline_id);
    let Some((_, policies)) = known else { return false };
    request.policy_container = RequestPolicyContainer::PolicyContainer(policies.clone());
    if let Some(client) = &mut request.client {
        client.policy_container = policies.clone();
    }
    // What the part of the page says about itself still counts, unless it is only the usual.
    let is_usual = [ReferrerPolicy::EmptyString, ReferrerPolicy::default()];
    if is_usual.contains(&request.referrer_policy) {
        request.referrer_policy = policies.referrer_policy;
    }
    true
}

/// What a page says about itself.
pub(crate) fn policies(headers: &HeaderMap) -> CspList {
    let mut all = CspList(Vec::new());
    let mut add = |name: HeaderName, disposition| {
        for value in headers.get_all(name) {
            // One odd letter doesn't make the whole policy go away.
            let text: String = value.as_bytes().iter().copied().map(char::from).collect();
            all.append(CspList::parse(&text, PolicySource::Header, disposition));
        }
    };
    add(CONTENT_SECURITY_POLICY, PolicyDisposition::Enforce);
    add(CONTENT_SECURITY_POLICY_REPORT_ONLY, PolicyDisposition::Report);
    all
}

#[cfg(test)]
mod tests {
    use net_traits::request::{Destination, RequestMode};
    use net_traits::{ResourceFetchTiming, ResourceTimingType};
    use servo_base::id::{PipelineNamespace, PipelineNamespaceId};

    use super::*;
    use crate::test_requests::{request, url};

    #[test]
    fn what_comes_early_keeps_to_the_policies_of_its_page() {
        PipelineNamespace::install(PipelineNamespaceId(4));
        let page = PipelineId::new();
        let picture = || {
            let request =
                request("https://a.example/a.png", Destination::Image, "https://a.example/");
            request.pipeline_id(Some(page))
        };
        assert!(!add_policies(&mut picture()), "nobody knows the page yet");

        let address = url("https://a.example/");
        let asked = request(address.as_str(), Destination::Document, address.as_str());
        let asked = asked.mode(RequestMode::Navigate).pipeline_id(Some(page)).build();
        let arrive = |headers: &[(&'static str, &'static str)]| {
            let timing = ResourceFetchTiming::new(ResourceTimingType::Navigation);
            let mut answer = Response::new(address.clone(), timing);
            for (name, value) in headers {
                answer.headers.append(*name, value.parse().unwrap());
            }
            note(&asked, &answer);
        };
        let policies = || {
            let mut picture = picture();
            assert!(add_policies(&mut picture));
            let RequestPolicyContainer::PolicyContainer(policies) = picture.policy_container else {
                panic!("it has none")
            };
            assert_eq!(picture.referrer_policy, policies.referrer_policy);
            policies.csp_list.as_ref().map(|list| (list.0.len(), list.to_string()))
        };
        arrive(&[]);
        assert_eq!(policies(), None);
        arrive(&[
            ("content-security-policy", "img-src 'none', script-src 'self'"),
            ("content-security-policy", "font-src 'none'"),
            ("content-security-policy-report-only", "style-src 'none'"),
            ("referrer-policy", "no-referrer"),
        ]);
        let (count, text) = policies().unwrap();
        assert!(count == 4 && text.contains("img-src 'none'"), "{text}");
    }
}
