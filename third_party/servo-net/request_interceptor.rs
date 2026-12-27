/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use hedgewren_gate::{Asker, Reply, StandIn};
use content_security_policy::Destination;
use embedder_traits::{GenericEmbedderProxy, WebResourceRequest, WebResourceResponseMsg};
use http::HeaderValue;
use http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CONTENT_TYPE};
use log::error;
use net_traits::http_status::HttpStatus;
use net_traits::request::Request;
use net_traits::response::{Response, ResponseBody};
use net_traits::{NetworkError, ResourceFetchTimingContainer};

use crate::embedder::NetToEmbedderMsg;

#[derive(Clone)]
pub struct RequestInterceptor {
    embedder_proxy: GenericEmbedderProxy<NetToEmbedderMsg>,
}

impl RequestInterceptor {
    pub fn new(embedder_proxy: GenericEmbedderProxy<NetToEmbedderMsg>) -> RequestInterceptor {
        RequestInterceptor { embedder_proxy }
    }

    /// Hedgewren patch 4: returns whether the browser heard that a website wants something from the
    /// person's home.
    pub(crate) async fn intercept_request(
        &self,
        request: &mut Request,
        response: &mut Option<Response>,
        timing_info: &ResourceFetchTimingContainer,
    ) -> bool {
        // Hedgewren patch 4: a rule of the web already forbids this, such as the policy of the page.
        // Nothing here may allow it again.
        if response.is_some() && request.destination != Destination::Document {
            return false;
        }
        // Hedgewren patch 4: the window can be busy, and a page has many parts, so only pages wait
        // for it.
        if let Some(reply) = hedgewren_gate::check_part(request) {
            *response = answer(reply, request, timing_info);
            // Whoever goes on is no stranger. Where the name leads can still change that, so this must
            // not look again: another request may have looked it up just now.
            return false;
        }
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let is_for_main_frame = matches!(request.destination, Destination::Document);
        let web_resource_request = WebResourceRequest {
            method: request.method.clone(),
            // Hedgewren patch 4: the address after a redirect, and a note about who asked.
            url: request.current_url(),
            headers: hedgewren_gate::headers_with_asker(request),
            destination: request.destination,
            referrer_url: request.referrer.to_url().cloned(),
            is_for_main_frame,
            is_redirect: request.redirect_count > 0,
        };
        let is_stranger = Asker::read(&web_resource_request.headers) == Asker::Stranger;

        self.embedder_proxy
            .send(NetToEmbedderMsg::WebResourceRequested(
                request.target_webview_id,
                web_resource_request,
                sender,
            ));

        // TODO: use done_chan and run in CoreResourceThreadPool.
        let mut accumulated_body = Vec::new();
        while let Some(message) = receiver.recv().await {
            match message {
                WebResourceResponseMsg::Start(webresource_response) => {
                    let timing = timing_info.inner().clone();
                    let mut response_override =
                        Response::new(webresource_response.url.into(), timing);
                    response_override.headers = webresource_response.headers;
                    response_override.status = HttpStatus::new(
                        webresource_response.status_code,
                        webresource_response.status_message,
                    );
                    *response = Some(response_override);
                },
                WebResourceResponseMsg::SendBodyData(data) => {
                    accumulated_body.push(data);
                },
                WebResourceResponseMsg::FinishLoad => {
                    if accumulated_body.is_empty() {
                        break;
                    }
                    let Some(response) = response.as_mut() else {
                        error!("Received unexpected FinishLoad message");
                        break;
                    };
                    *response.body.lock() =
                        ResponseBody::Done(accumulated_body.into_iter().flatten().collect());
                    break;
                },
                WebResourceResponseMsg::CancelLoad => {
                    *response = Some(Response::network_error(NetworkError::LoadCancelled));
                    break;
                },
                WebResourceResponseMsg::DoNotIntercept => break,
            }
        }
        is_stranger
    }
}

/// Hedgewren patch 4: what takes the place of an answer from the internet, if anything does.
fn answer(
    reply: Reply,
    request: &Request,
    timing_info: &ResourceFetchTimingContainer,
) -> Option<Response> {
    match reply {
        Reply::GoOn => None,
        Reply::Cancel => Some(Response::network_error(NetworkError::LoadCancelled)),
        Reply::EmptyPage => {
            let mut page = Response::new(request.current_url(), timing_info.inner().clone());
            page.headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/html"));
            Some(page)
        },
        Reply::StandIn(StandIn { media, body }) => {
            let mut page = Response::new(request.current_url(), timing_info.inner().clone());
            page.headers.insert(CONTENT_TYPE, HeaderValue::from_static(media));
            // Scripts often ask in a way that needs the permission of the website.
            page.headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
            *page.body.lock() = ResponseBody::Done(body.to_vec());
            Some(page)
        },
    }
}
