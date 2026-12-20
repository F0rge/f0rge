//! Clerk session tokens for tests, signed with a synthetic key that no deployment knows.
//! It is the key `libs/rust/identity/tests` already publishes.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use firstout_backend::infrastructure::clerk::KeySource;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, crypto, encode};
use serde_json::{Value, json};

pub const ISSUER: &str = "https://synthetic.clerk.accounts.dev";

const PRIVATE_KEY: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCbBewuTsB/xalx
usY8ItrtJjEqJylJsHEF4UOwXJeRwTphidTbVhQmbSE/tSXSik5+jrda1iGt8P7p
0xRZEuVT640cvtntWGtZNAb749kRWR2LpNXMQV/WTX644CU2KKR1wJy4LiLXFvtW
7hBNvCa6AfZ0meZ8vVpSDFYlgHgcyiDFi+G3p1pmYotryKzJD+UU8b+msLNmXtUI
rx4VV8VmzUfI97tnvqEwseFNX8sdEmlWOaIuINOD3OaqHTh3J7JhRiTRCyntG5ot
6U5V/u3JaaZA9khexFxYTlSJpsirMtdvwUjVWvvldlLNPxwDINz9KTkePBD1gPuv
V44C60GNAgMBAAECggEAOz/QPQKsYClT0bvo+CL6OZlXQR0mkpt1FyI5lLZO185a
Wd0sFYiYuvcKtiauBgIGbihtu7ILvUdWpleed0zZiXGFxW7MLAKXRMi1wqAa3p6I
xE6DyEVUM7v6qv5AOqrd8INlYp9/gWWvOlJSuOMoif8mCvqnNRXJ54H/iuXHAnlG
HZxUn9xkemYJTlstY2MPSGH/BYt8BGWmf6G3PtTU0dmuAiK0PDvV0N7woshPbjQT
0FWNA1PEvoQKJQ/ScgQ6mxWOLA+0yx2fMTF1MVnB3iKOiKkJKlMsMnix+2UcWrpr
CSIfn8qR3XbNwbwYWKeXq4hM/l4dAfMVblXHu7IMoQKBgQDOVqDEo+IyelNDCP3v
8C1K4ox7GcN2urTO+JiweJXqcHtZycUkYa32Y9BGq6nb8U02Bz8ecg2I/Slg4+lP
5caWAG2XCVT4YyVIOsf8K8BMPnthZNd/79xCYaKPnlcNzamRtmG7A9MjtSZf3PMv
L03jZi5NIV70pxVx2DCeqnw5FwKBgQDAVYwAFxyuBpti/unZ40O1olDqNQF/jc25
eop2HC8imZ25thgdiOKdGQkpdD2jZFCBBSHzk9cH8p7Ua0MfFcRn2kMo8yZIKI7I
2GMTLcVs429TN54RvYSxVLrufqhdFbhPFy85a2Le5JfJJvokDPoi2SByF7tjxD1Z
QjqT61f4+wKBgQCNtFCUuzgNEpU75GEA9yEj3JI9uGPUlkS2H2Q9TZMnfjg4YalS
YwLlw4a2Ag6VThKImFFwx0MkYTiZoewJQvQu7/xTTcVdEDn6cOQG+sUFl6OEL40P
/9p0fDj4CPYgNK3PtEFJ/kZyr2W7UDJypToIgZQqxFBCFL1VgfNiBBNr4QKBgQCv
0gQnWPloxLVra+hOvIh7FCSv1UDHX9P+iFzm16DnGlKrICEvbqDqR6audIqcQOmu
6Ag/aJibtVkoid1UH0vqPAZE+vG16Q2N4PHA6Iifn9F221LumLcifHhd6P70CRTx
iBotfVNmusVepvjn180Z6i7U3Yj6DLygSgDOk8dZ3QKBgBWKTqEqzukOmhRhQc1+
Wra9zlywnMm70WItveGRJ1dU3lcR0AL6gkwZsnDPQyJ2Cqk4TuwzyFmH84lozMls
m/DSnTOAFM1hsTNLm2a42YlObzCa1sSl/u3WILbI83Gsp12J6C+cEBmAyVldR2kf
kxXkd1XVfquv286C3VhTQ9xB
-----END PRIVATE KEY-----
"#;
const MODULUS: &str = "mwXsLk7Af8WpcbrGPCLa7SYxKicpSbBxBeFDsFyXkcE6YYnU21YUJm0hP7Ul0opOfo63WtYhrfD-6dMUWRLlU-uNHL7Z7VhrWTQG--PZEVkdi6TVzEFf1k1-uOAlNiikdcCcuC4i1xb7Vu4QTbwmugH2dJnmfL1aUgxWJYB4HMogxYvht6daZmKLa8isyQ_lFPG_prCzZl7VCK8eFVfFZs1HyPe7Z76hMLHhTV_LHRJpVjmiLiDTg9zmqh04dyeyYUYk0Qsp7RuaLelOVf7tyWmmQPZIXsRcWE5UiabIqzLXb8FI1Vr75XZSzT8cAyDc_Sk5HjwQ9YD7r1eOAutBjQ";

const KEY_ID: &str = "synthetic-key";

/// What the issuer's `jwks.json` would hold.
pub fn jwks() -> Value {
    json!({"keys": [{"kty": "RSA", "kid": KEY_ID, "alg": "RS256", "use": "sig", "n": MODULUS, "e": "AQAB"}]})
}

pub fn key_source() -> KeySource {
    KeySource::Fixed(Box::new(
        DecodingKey::from_rsa_components(MODULUS, "AQAB").unwrap(),
    ))
}

/// Who a token is for. Python's `signed_clerk_token(subject, org_id=..., org_slug=...)`.
#[derive(Debug, Clone)]
pub struct Token(Value);

impl Token {
    /// A session without an organisation. `sid` is `sess_test_<subject>`.
    pub fn new(subject: &str) -> Self {
        let now = unix_now();
        Self(json!({
            "iss": ISSUER,
            "sub": subject,
            "sid": format!("sess_test_{subject}"),
            "iat": now,
            "nbf": now,
            "exp": now + 300,
            "azp": "http://test",
        }))
    }

    pub fn organisation(self, id: &str, slug: &str) -> Self {
        self.claim("o", json!({"id": id, "slg": slug, "rol": "member"}))
    }

    /// Sets any claim; `null` removes it.
    pub fn claim(mut self, name: &str, value: impl Into<Value>) -> Self {
        let claims = self.0.as_object_mut().unwrap();
        match value.into() {
            Value::Null => claims.remove(name),
            value => claims.insert(name.to_owned(), value),
        };
        self
    }

    pub fn sign(&self) -> String {
        self.sign_as(KEY_ID)
    }

    /// Signed by the same key under another key ID.
    pub fn sign_as(&self, key_id: &str) -> String {
        let key = EncodingKey::from_rsa_pem(PRIVATE_KEY.as_bytes()).unwrap();
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(key_id.to_owned());
        encode(&header, &self.0, &key).unwrap()
    }

    /// Clerk's session minter can add a numeric original issue time to the signed header.
    /// Construct the wire format independently of the verifier's header representation.
    pub fn sign_renewal(&self, original_iat: u64) -> String {
        let header = json!({"alg": "RS256", "typ": "JWT", "kid": KEY_ID, "oiat": original_iat});
        let part = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let input = format!("{}.{}", part(&header), part(&self.0));
        let key = EncodingKey::from_rsa_pem(PRIVATE_KEY.as_bytes()).unwrap();
        let signature = crypto::sign(input.as_bytes(), &key, Algorithm::RS256).unwrap();
        format!("{input}.{signature}")
    }

    /// The same claims under a shared secret: the retired local format, never accepted.
    pub fn sign_with_secret(&self) -> String {
        let key = EncodingKey::from_secret(b"test-jwt-secret-for-tests-only-32b");
        encode(&Header::new(Algorithm::HS256), &self.0, &key).unwrap()
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}
