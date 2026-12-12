//! A made-up music service for the demo (`jukeletd demo --made-up-service`): the demo's Spotify source speaks to it
//! in place of the service, so that a sign-in can be tried, and tested end to end, without an account, an app at the
//! service or a network. It answers in this program, as the service's two hosts would: the token endpoint gives
//! tokens for any code to the demo's app, and the Web API says who signed in. A browser is sent to its sign-in page,
//! `https://accounts.example/authorize`, which nothing serves: a test that drives a browser answers it there itself.

use jukelet_plugin_spotify::http::{Exchange, Method, Request, Response};
use jukelet_plugin_spotify::sign_in::Hosts;
use std::sync::Arc;

/// The client ID of the demo's app at the made-up service.
pub const CLIENT_ID: &str = "0123456789abcdef0123456789abcdef";

/// The made-up service's two hosts, under a name reserved for examples (RFC 2606), which no network resolves.
pub fn hosts() -> Hosts {
    Hosts {
        accounts: "https://accounts.example".into(),
        api: "https://api.example".into(),
    }
}

/// Who signs in at the made-up service, whatever account a person names there.
pub const WHO: &str = "Ada (made up)";

/// The made-up service's answers to the requests of the demo's Spotify source.
pub fn exchange() -> Exchange {
    Arc::new(|request: &Request| Ok(answer(request)))
}

fn answer(request: &Request) -> Response {
    let json = |status: u16, body: String| Response {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        body: body.into_bytes(),
    };
    let accounts = hosts().accounts;
    let api = hosts().api;
    let path = request.url.split('?').next().unwrap_or_default();
    match request.method {
        Method::Post if path == format!("{accounts}/api/token") => {
            let form = request.body.as_deref().unwrap_or_default();
            let field = |name: &str| {
                (form.split('&'))
                    .filter_map(|pair| pair.split_once('='))
                    .find_map(|(key, value)| (key == name).then_some(value))
            };
            let grant = field("grant_type");
            // The app is the demo's, with no secret, and a code comes with its proof key, as the service asks.
            let valid = field("client_id") == Some(CLIENT_ID)
                && match grant {
                    Some("authorization_code") => {
                        field("code").is_some_and(|code| !code.is_empty())
                            && field("code_verifier").is_some_and(|verifier| verifier.len() >= 43)
                    }
                    Some("refresh_token") => field("refresh_token").is_some(),
                    _ => false,
                };
            match valid {
                true => json(
                    200,
                    format!(
                        "{{\"access_token\":\"made-up-access\",\"token_type\":\"Bearer\",\"expires_in\":3600,\
                         \"refresh_token\":\"made-up-refresh\",\"scope\":\"{}\"}}",
                        jukelet_plugin_spotify::sign_in::SCOPES.join(" ")
                    ),
                ),
                false => json(400, "{\"error\":\"invalid_grant\"}".into()),
            }
        }
        Method::Get if path == format!("{api}/v1/me") => json(
            200,
            format!(
                "{{\"id\":\"made-up-user\",\"account_id\":\"made-up-account\",\"display_name\":\"{WHO}\"}}"
            ),
        ),
        // A page of a list has nothing in it; anything else is not there.
        Method::Get if path.starts_with(&format!("{api}/v1/me/")) => json(
            200,
            "{\"items\":[],\"next\":null,\"total\":0,\"limit\":50,\"offset\":0}".into(),
        ),
        _ => json(
            404,
            "{\"error\":{\"status\":404,\"message\":\"the made-up service has nothing here\"}}"
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(form: &str) -> u16 {
        answer(&Request {
            method: Method::Post,
            url: "https://accounts.example/api/token".into(),
            headers: Vec::new(),
            body: Some(form.into()),
        })
        .status
    }

    #[test]
    fn the_token_endpoint_takes_a_code_with_its_proof_key_for_the_demos_app() {
        let verifier = "v".repeat(43);
        let code = format!(
            "grant_type=authorization_code&code=made-up&redirect_uri=x&client_id={CLIENT_ID}&code_verifier={verifier}"
        );
        assert_eq!(post(&code), 200);
        assert_eq!(post(&code.replace(CLIENT_ID, "another")), 400);
        assert_eq!(post(&code.replace(&verifier, "short")), 400);
        assert_eq!(post(&code.replace("code=made-up&", "")), 400);
        assert_eq!(
            post(&format!(
                "grant_type=refresh_token&refresh_token=made-up&client_id={CLIENT_ID}"
            )),
            200
        );
        let me = answer(&Request {
            method: Method::Get,
            url: "https://api.example/v1/me".into(),
            headers: Vec::new(),
            body: None,
        });
        assert!(String::from_utf8_lossy(&me.body).contains(WHO));
    }
}
