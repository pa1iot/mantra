//! "Continue with ChatGPT": OpenAI's sign-in for open-source, locally run apps.
//! https://developers.openai.com/siwc/token-sharing-open-source
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as B64};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::{APP_NAME, store};

const ISSUER: &str = "https://auth.openai.com";
const AUTHORIZE: &str = "https://auth.openai.com/api/accounts/authorize";
const TOKEN: &str = "https://auth.openai.com/api/accounts/oauth/token";
const REVOKE: &str = "https://auth.openai.com/api/accounts/oauth/revoke";
const JWKS: &str = "https://auth.openai.com/.well-known/jwks.json";
const RESOURCE: &str = "https://api.openai.com/v1";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const FILE: &str = "session.bin";

/// Everything saved on disk, encrypted for this Windows user.
/// The client ID outlives sign-out: OpenAI asks apps to reuse it.
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Account {
    host_id: String,
    client_id: Option<String>,
    subject: String,
    pub email: String,
    tokens: Option<Tokens>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Tokens {
    id: String,
    access: String,
    refresh: String,
    expires_at: u64,
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    /// Missing when plan use was not allowed.
    refresh_token: Option<String>,
    id_token: Option<String>,
    expires_in: u64,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    nonce: Option<String>,
    /// Accounts made with a phone number may have none.
    email: Option<String>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("Windows random numbers");
    b
}

fn uuid_urn() -> String {
    let mut b = random::<16>();
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("urn:uuid:{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn http() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .https_only(true)
        .tls_config(crate::windows_trust())
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into()
}

impl Account {
    pub fn load() -> Result<Self, String> {
        let mut account: Account = match store::read_secret(FILE)? {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| "The saved sign-in is damaged.")?,
            None => Account::default(),
        };
        if account.host_id.is_empty() {
            account.host_id = uuid_urn();
            account.save()?;
        }
        Ok(account)
    }

    fn save(&self) -> Result<(), String> {
        store::write_secret(FILE, &serde_json::to_vec(self).map_err(|e| e.to_string())?)
    }

    pub fn signed_in(&self) -> bool {
        self.tokens.is_some()
    }

    pub fn sign_in(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let redirect = format!("http://127.0.0.1:{port}/auth/callback");
        let (state, nonce, verifier) =
            (B64.encode(random::<32>()), B64.encode(random::<32>()), B64.encode(random::<48>()));
        let url = self.authorize_url(&redirect, &state, &nonce, &verifier);
        webbrowser::open(url.as_str()).map_err(|e| format!("The browser did not open: {e}"))?;

        let back = wait_for_callback(&listener, &state, cancel).inspect_err(|_| {
            // OpenAI shows a registration it no longer accepts only in the browser, so the next attempt
            // starts afresh. Otherwise nobody could ever get past it.
            if self.tokens.is_none() && self.client_id.take().is_some() {
                self.subject.clear();
                let _ = self.save();
            }
        })?;
        let client = match (&self.client_id, back.client_id) {
            (Some(saved), Some(new)) if *saved != new => return Err("OpenAI returned a different app ID.".into()),
            (Some(saved), _) => saved.clone(),
            (None, Some(new)) => new,
            (None, None) => return Err("OpenAI did not finish registering the app.".into()),
        };
        // Kept even if the next step fails: OpenAI expects the same ID on the next attempt.
        self.client_id = Some(client.clone());
        self.save()?;
        let reply = token_request(&[
            ("grant_type", "authorization_code"),
            ("client_id", &client),
            ("code", &back.code),
            ("code_verifier", &verifier),
            ("redirect_uri", &redirect),
            ("resource", RESOURCE),
        ])
        .map_err(|e| e.1)?;
        let id = reply.id_token.ok_or("OpenAI sent no identity.")?;
        let claims = check_id_token(&id, &client)?;
        if claims.nonce.as_deref() != Some(&nonce) {
            return Err("The sign-in reply does not belong to this request.".into());
        }
        if !self.subject.is_empty() && self.subject != claims.sub {
            // One registration belongs to one account; the next attempt registers afresh.
            self.client_id = None;
            self.subject.clear();
            self.tokens = None;
            self.save()?;
            return Err("That is a different ChatGPT account. Sign in once more to use it.".into());
        }
        self.subject = claims.sub;
        self.email = claims.email.unwrap_or_default();
        let granted = reply.scope.unwrap_or_default().split(' ').any(|s| s == PLAN_SCOPE);
        self.tokens = reply.refresh_token.filter(|_| granted).map(|refresh| Tokens {
            id,
            access: reply.access_token,
            refresh,
            expires_at: now() + reply.expires_in,
        });
        self.save()?;
        if self.signed_in() { Ok(()) } else { Err("ChatGPT plan use was not allowed for this app.".into()) }
    }

    fn authorize_url(&self, redirect: &str, state: &str, nonce: &str, verifier: &str) -> Url {
        let mut url = Url::parse(AUTHORIZE).unwrap();
        let mut q = url.query_pairs_mut();
        match &self.client_id {
            Some(id) => {
                q.append_pair("client_id", id);
                if let Some(t) = &self.tokens {
                    q.append_pair("id_token_hint", &t.id);
                }
            }
            None => {
                q.append_pair("client_id", "dynamic_agent_client").append_pair("agent_name_hint", APP_NAME);
            }
        }
        q.append_pair("ext_agent_host_id", &self.host_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", redirect)
            .append_pair("scope", SCOPES)
            .append_pair("resource", RESOURCE)
            .append_pair("state", state)
            .append_pair("nonce", nonce)
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &B64.encode(Sha256::digest(verifier)));
        drop(q);
        url
    }

    /// A token good for at least another minute.
    pub fn access_token(&mut self) -> Result<String, String> {
        let tokens = self.tokens.as_ref().ok_or("Sign in with ChatGPT first.")?;
        if tokens.expires_at > now() + 60 {
            return Ok(tokens.access.clone());
        }
        let client = self.client_id.clone().ok_or("Sign in with ChatGPT first.")?;
        match token_request(&[
            ("grant_type", "refresh_token"),
            ("client_id", &client),
            ("refresh_token", &tokens.refresh.clone()),
            ("resource", RESOURCE),
        ]) {
            Ok(r) => {
                let id = r.id_token.unwrap_or_else(|| tokens.id.clone());
                let access = r.access_token.clone();
                self.tokens = Some(Tokens {
                    id,
                    access: r.access_token,
                    refresh: r.refresh_token.unwrap_or_else(|| tokens.refresh.clone()),
                    expires_at: now() + r.expires_in,
                });
                self.save()?;
                Ok(access)
            }
            Err((code, message)) => {
                if matches!(
                    code.as_str(),
                    "invalid_grant" | "invalid_refresh_token" | "token_expired" | "refresh_token_expired"
                        | "refresh_token_invalidated" | "refresh_token_reused"
                ) {
                    self.tokens = None;
                    self.save()?;
                    return Err("The sign-in ended. Continue with ChatGPT again.".into());
                }
                Err(message)
            }
        }
    }

    /// Always forgets the tokens here; an error means OpenAI did not confirm.
    pub fn sign_out(&mut self) -> Result<(), String> {
        let Some(tokens) = self.tokens.take() else { return Ok(()) };
        self.save()?;
        let client = self.client_id.clone().unwrap_or_default();
        let form = [("token", tokens.refresh.as_str()), ("token_type_hint", "refresh_token"), ("client_id", &client)];
        for pause in [0, 1, 3] {
            std::thread::sleep(Duration::from_secs(pause));
            if http().post(REVOKE).send_form(form).is_ok_and(|r| r.status() == 200) {
                return Ok(());
            }
        }
        Err("Signed out here, but OpenAI did not confirm. You can disconnect the app in ChatGPT Settings.".into())
    }
}

/// Err is (OAuth error code, message to show). Neither ever holds a token.
fn token_request(form: &[(&str, &str)]) -> Result<TokenReply, (String, String)> {
    let fail = |m: String| (String::new(), m);
    let mut r = http().post(TOKEN).send_form(form.iter().copied()).map_err(|e| fail(format!("OpenAI: {e}")))?;
    let status = r.status().as_u16();
    if status == 200 {
        return r.body_mut().read_json().map_err(|_| fail("OpenAI sent an unreadable sign-in reply.".into()));
    }
    let v: serde_json::Value = r.body_mut().read_json().unwrap_or_default();
    let code = v["error"].as_str().or(v["error"]["code"].as_str()).unwrap_or_default().to_string();
    let message = format!("OpenAI refused the sign-in ({status} {code}).");
    Err((code, message))
}

fn check_id_token(token: &str, client: &str) -> Result<Claims, String> {
    let keys: jsonwebtoken::jwk::JwkSet = http()
        .get(JWKS)
        .call()
        .and_then(|mut r| r.body_mut().read_json())
        .map_err(|e| format!("OpenAI's signing keys: {e}"))?;
    verify_id_token(token, client, &keys)
}

fn verify_id_token(token: &str, client: &str, keys: &jsonwebtoken::jwk::JwkSet) -> Result<Claims, String> {
    use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, errors::Error, errors::ErrorKind};
    let bad = |e: Error| match e.kind() {
        // OpenAI made it seconds ago, so it is this computer that is wrong.
        ErrorKind::ExpiredSignature => "wrong_clock".to_string(),
        _ => format!("OpenAI's identity reply could not be verified: {e}"),
    };
    let kid = decode_header(token).map_err(bad)?.kid.ok_or("The identity has no key ID.")?;
    let key = keys.find(&kid).ok_or("The identity uses an unknown key.")?;
    let mut rules = Validation::new(Algorithm::RS256);
    rules.set_audience(&[client]);
    rules.set_issuer(&[ISSUER]);
    rules.set_required_spec_claims(&["exp", "aud", "iss", "sub"]);
    Ok(decode::<Claims>(token, &DecodingKey::from_jwk(key).map_err(bad)?, &rules).map_err(bad)?.claims)
}

#[derive(Debug, PartialEq)]
struct Callback {
    code: String,
    client_id: Option<String>,
}

/// None: not our callback, keep waiting. Err: the person or OpenAI said no.
fn parse_callback(target: &str, state: &str) -> Option<Result<Callback, String>> {
    let url = Url::parse("http://127.0.0.1").unwrap().join(target).ok()?;
    let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    if url.path() != "/auth/callback" || get("state").as_deref() != Some(state) {
        return None;
    }
    if let Some(e) = get("error") {
        if e == "access_denied" {
            return Some(Err("Sign-in was cancelled.".into()));
        }
        let why: String = get("error_description").unwrap_or_default().chars().take(200).collect();
        return Some(Err(format!("OpenAI: {e}. {why}")));
    }
    Some(get("code").map(|code| Callback { code, client_id: get("client_id") }).ok_or("OpenAI sent no code.".into()))
}

fn wait_for_callback(listener: &TcpListener, state: &str, cancel: &AtomicBool) -> Result<Callback, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let end = Instant::now() + Duration::from_secs(300);
    while Instant::now() < end && !cancel.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(result) = answer(stream, state) {
                    return result;
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Sign-in was cancelled or took too long.".into())
}

fn answer(mut stream: TcpStream, state: &str) -> Option<Result<Callback, String>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut buf = Vec::new();
    let mut part = [0; 2048];
    while !buf.windows(2).any(|w| w == b"\r\n") && buf.len() < 16384 {
        match stream.read(&mut part) {
            Ok(n) if n > 0 => buf.extend_from_slice(&part[..n]),
            _ => break,
        }
    }
    let line = String::from_utf8_lossy(&buf);
    let mut words = line.split_whitespace();
    let result = match (words.next(), words.next()) {
        (Some("GET"), Some(target)) => parse_callback(target, state),
        _ => None,
    };
    let (status, body) = match &result {
        Some(Ok(_)) => ("200 OK", "<h1>✅</h1><p>మీరు ఈ పేజీ మూసి యాప్‌కు వెళ్ళవచ్చు.<br>You can close this page and return to the app.</p>"),
        Some(Err(_)) => ("200 OK", "<h1>❌</h1><p>లాగిన్ పూర్తి కాలేదు. యాప్‌కు వెళ్ళండి.<br>Sign-in did not finish. Return to the app.</p>"),
        None => ("404 Not Found", "Not found"),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_needs_our_path_and_state() {
        assert_eq!(parse_callback("/auth/callback?code=c&state=wrong", "s"), None);
        assert_eq!(parse_callback("/callback?code=c&state=s", "s"), None);
        let ok = parse_callback("/auth/callback?code=c&state=s&client_id=oaiapp_1", "s").unwrap().unwrap();
        assert_eq!(ok, Callback { code: "c".into(), client_id: Some("oaiapp_1".into()) });
        assert!(parse_callback("/auth/callback?error=access_denied&state=s", "s").unwrap().is_err());
    }

    #[test]
    fn first_and_returning_sign_in_urls() {
        let mut a = Account { host_id: uuid_urn(), ..Default::default() };
        let q = |a: &Account| -> std::collections::HashMap<String, String> {
            a.authorize_url("http://127.0.0.1:5/auth/callback", "s", "n", "v").query_pairs().into_owned().collect()
        };
        let first = q(&a);
        assert_eq!(first["client_id"], "dynamic_agent_client");
        assert_eq!(first["agent_name_hint"], APP_NAME);
        assert_eq!(first["scope"], SCOPES);
        // RFC 7636 style check: base64url(SHA-256("v")), no padding.
        assert_eq!(first["code_challenge"].len(), 43);
        a.client_id = Some("oaiapp_1".into());
        let again = q(&a);
        assert_eq!(again["client_id"], "oaiapp_1");
        assert!(!again.contains_key("agent_name_hint"));
    }

    #[test]
    fn host_id_is_uuid_v4() {
        let id = uuid_urn();
        assert_eq!(id.len(), 45);
        assert_eq!(&id[23..24], "4");
    }

    #[test]
    fn forged_identity_is_rejected() {
        let head = B64.encode(r#"{"alg":"none","kid":"k"}"#);
        let body = B64.encode(r#"{"sub":"x","aud":"c","iss":"https://auth.openai.com","exp":9999999999}"#);
        let none = jsonwebtoken::jwk::JwkSet { keys: vec![] };
        assert!(verify_id_token(&format!("{head}.{body}."), "c", &none).is_err());
    }

    #[test]
    fn a_signed_identity_is_accepted_only_for_this_app() {
        let f: serde_json::Value = serde_json::from_str(include_str!("../tests/identity.json")).unwrap();
        let keys = serde_json::from_value(f["keys"].clone()).unwrap();
        let token = f["token"].as_str().unwrap();
        let claims = verify_id_token(token, "oaiapp_1", &keys).unwrap();
        assert_eq!((claims.sub.as_str(), claims.nonce.as_deref()), ("user1", Some("n1")));
        assert!(verify_id_token(token, "oaiapp_2", &keys).is_err());
        let (signed, signature) = token.rsplit_once('.').unwrap();
        let forged = format!("{signed}.{}", signature.chars().rev().collect::<String>());
        assert!(verify_id_token(&forged, "oaiapp_1", &keys).is_err());
    }

    #[test]
    fn replies_without_email_or_refresh_token_are_understood() {
        let claims: Claims = serde_json::from_str(r#"{"sub":"u","nonce":"n","email":null}"#).unwrap();
        assert_eq!(claims.email, None);
        let reply: TokenReply = serde_json::from_str(r#"{"access_token":"a","expires_in":3600}"#).unwrap();
        assert!(reply.refresh_token.is_none());
    }

    #[test]
    fn loopback_ignores_strangers_then_accepts() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            for path in ["/favicon.ico", "/auth/callback?code=bad&state=no", "/auth/callback?code=good&state=s"] {
                let mut c = TcpStream::connect(addr).unwrap();
                write!(c, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let _ = c.read_to_string(&mut String::new());
            }
        });
        assert_eq!(wait_for_callback(&l, "s", &AtomicBool::new(false)).unwrap().code, "good");
        t.join().unwrap();
    }
}
