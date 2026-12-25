//! HTTP transport to Divoom devices (`POST http://<ip>/post`, or
//! `POST http://<ip>:9000/divoom_api` for port 9000) and the Divoom cloud.
//! Payload shapes live in `divoom_protocol.rs`.

use std::collections::HashMap;
use std::error::Error as _;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::Value;

use crate::divoom_protocol::{
    check_cloud_response, check_device_response, device_post_url, get_5lcd_info_body,
    is_divoom_api_port, parse_clock_catalogue, parse_device_list, parse_lcd_info, with_local_token,
    CLOUD_BASE_URL, PATH_5LCD_INFO, PATH_CLOCK_LIST, PATH_FIND_DEVICE, PATH_WHOLE_CLOCK_LIST,
};
use crate::models::{CatalogDial, DivoomDevice, LcdInfoResponse};

pub const DEVICE_TIMEOUT: Duration = Duration::from_millis(500);
/// Minimum HTTP timeout for port 9000 (`/divoom_api`): offline Hardware 402
/// firmware waits ~5 s for cloud sync before returning `"command timeout"`.
pub const DIVOOM_API_TIMEOUT: Duration = Duration::from_secs(8);
pub const CLOUD_TIMEOUT: Duration = Duration::from_secs(10);

pub fn effective_timeout(ip: &str, timeout: Duration) -> Duration {
    if is_divoom_api_port(ip) {
        timeout.max(DIVOOM_API_TIMEOUT)
    } else {
        timeout
    }
}

fn format_reqwest_error(err: &reqwest::Error) -> String {
    let mut msg = err.to_string();
    let mut source = err.source();
    while let Some(s) = source {
        msg.push_str(": ");
        msg.push_str(&s.to_string());
        source = s.source();
    }
    msg
}

fn client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))
}

/// Per-device `LocalToken`, keyed by IP. The frontend owns the persisted copy
/// (localStorage) and pushes it here via the `set_local_token` command.
fn local_tokens() -> &'static Mutex<HashMap<String, u32>> {
    static TOKENS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    TOKENS.get_or_init(Default::default)
}

pub fn set_local_token(ip: &str, token: Option<u32>) {
    let mut tokens = local_tokens().lock().unwrap_or_else(|e| e.into_inner());
    match token {
        Some(token) => tokens.insert(ip.to_string(), token),
        None => tokens.remove(ip),
    };
}

fn local_token(ip: &str) -> Option<u32> {
    local_tokens()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(ip)
        .copied()
}

pub async fn send_command(ip: &str, command: &Value) -> Result<Value, String> {
    send_command_with_timeout(ip, command, DEVICE_TIMEOUT).await
}

/// Sends one device command, adding the device's `LocalToken` if one is set.
/// Fails on transport errors, non-2xx status, a non-JSON body, or a non-zero
/// `error_code`.
pub async fn send_command_with_timeout(
    ip: &str,
    command: &Value,
    timeout: Duration,
) -> Result<Value, String> {
    send_command_to_url(&device_post_url(ip), ip, command, effective_timeout(ip, timeout)).await
}

async fn send_command_to_url(
    url: &str,
    ip: &str,
    command: &Value,
    timeout: Duration,
) -> Result<Value, String> {
    let response = client(timeout)?
        .post(url)
        .json(&with_local_token(command, local_token(ip)))
        .send()
        .await
        .map_err(|e| format!("Failed to send command: {}", format_reqwest_error(&e)))?;

    if !response.status().is_success() {
        return Err(format!("Command failed with status: {}", response.status()));
    }

    let result: Value = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse response: {}", e))?;

    check_device_response(result)
}

async fn cloud_post(base_url: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let mut request = client(CLOUD_TIMEOUT)?.post(format!("{}{}", base_url, path));
    if let Some(body) = body {
        request = request.json(body);
    }

    let response = request
        .send()
        .await
        .map_err(|e| format!("Failed to request Divoom API: {}", format_reqwest_error(&e)))?;

    if !response.status().is_success() {
        return Err(format!("Divoom API returned status: {}", response.status()));
    }

    let json: Value = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse API response: {}", e))?;

    check_cloud_response(json)
}

/// Devices the Divoom cloud sees behind the same public IP.
pub async fn discover_via_divoom_api() -> Result<Vec<DivoomDevice>, String> {
    discover_devices_at(CLOUD_BASE_URL).await
}

pub async fn discover_devices_at(base_url: &str) -> Result<Vec<DivoomDevice>, String> {
    let json = cloud_post(base_url, PATH_FIND_DEVICE, None).await?;
    Ok(parse_device_list(&json))
}

/// Times Gate channel info (`Channel/Get5LcdInfoV2`, POST with JSON body per docs).
pub async fn get_5lcd_info_at(base_url: &str, device_id: u64) -> Result<LcdInfoResponse, String> {
    let json = cloud_post(base_url, PATH_5LCD_INFO, Some(&get_5lcd_info_body(device_id)))
        .await
        .map_err(|e| format!("Failed to get LCD info: {}", e))?;
    Ok(parse_lcd_info(&json, device_id))
}

/// The cloud's per-screen dial catalogue for a device (`Channel/GetClockList`).
pub async fn get_clock_list_at(base_url: &str, device_id: u64) -> Result<Vec<CatalogDial>, String> {
    let json = cloud_post(base_url, PATH_CLOCK_LIST, Some(&get_5lcd_info_body(device_id)))
        .await
        .map_err(|e| format!("Failed to get dial list: {}", e))?;
    Ok(parse_clock_catalogue(&json))
}

/// The cloud's whole-device dial catalogue (`Channel/Get5LcdClockListV2`),
/// with when each one was last picked.
pub async fn get_whole_clock_list_at(base_url: &str, device_id: u64) -> Result<Vec<CatalogDial>, String> {
    let json = cloud_post(base_url, PATH_WHOLE_CLOCK_LIST, Some(&get_5lcd_info_body(device_id)))
        .await
        .map_err(|e| format!("Failed to get whole dial list: {}", e))?;
    Ok(parse_clock_catalogue(&json))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// `MockServer::uri()` is `http://127.0.0.1:PORT`; devices are addressed by host only.
    pub(crate) fn host(server: &MockServer) -> String {
        server.uri().trim_start_matches("http://").to_string()
    }

    #[tokio::test]
    async fn send_command_posts_json_to_post_endpoint() {
        let server = MockServer::start().await;
        let cmd = json!({ "Command": "Channel/GetAllConf" });
        Mock::given(method("POST"))
            .and(path("/post"))
            .and(body_json(&cmd))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "error_code": 0, "Brightness": 42
            })))
            .expect(1)
            .mount(&server)
            .await;

        let result = send_command(&host(&server), &cmd).await.unwrap();
        assert_eq!(result["Brightness"], 42);
    }

    #[tokio::test]
    async fn send_command_to_divoom_api_endpoint_includes_local_token() {
        let server = MockServer::start().await;
        let device_addr = format!("{}:9000", host(&server).split(':').next().unwrap());
        let url = format!("{}/divoom_api", server.uri());
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .and(body_json(json!({ "Command": "Channel/GetAllConf", "LocalToken": 777 })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "error_code": 0, "Brightness": 55
            })))
            .expect(1)
            .mount(&server)
            .await;

        set_local_token(&device_addr, Some(777));
        let result = send_command_to_url(&url, &device_addr, &json!({ "Command": "Channel/GetAllConf" }), DEVICE_TIMEOUT)
            .await
            .unwrap();
        set_local_token(&device_addr, None);
        assert_eq!(result["Brightness"], 55);
    }

    #[test]
    fn effective_timeout_raises_port_9000_only() {
        assert_eq!(effective_timeout("192.168.200.10:9000", Duration::from_millis(500)), DIVOOM_API_TIMEOUT);
        assert_eq!(effective_timeout("192.168.200.10:9000", Duration::from_millis(1500)), DIVOOM_API_TIMEOUT);
        assert_eq!(effective_timeout("192.168.200.10:9000", Duration::from_secs(3)), DIVOOM_API_TIMEOUT);
        assert_eq!(effective_timeout("192.168.200.10:9000", Duration::from_secs(10)), Duration::from_secs(10));
        assert_eq!(effective_timeout("192.168.200.10", Duration::from_millis(500)), Duration::from_millis(500));
        assert_eq!(effective_timeout("127.0.0.1:8080", Duration::from_millis(1500)), Duration::from_millis(1500));
    }

    #[tokio::test]
    async fn send_command_to_divoom_api_handles_offline_timeout_and_errors() {
        let server = MockServer::start().await;
        let device_addr = format!("{}:9000", host(&server).split(':').next().unwrap());
        let url = format!("{}/divoom_api", server.uri());

        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 1, "ReturnMessage": "command timeout"
            })))
            .mount(&server)
            .await;

        send_command_to_url(&url, &device_addr, &json!({ "Command": "Channel/GetAllConf" }), DEVICE_TIMEOUT)
            .await
            .unwrap();

        server.reset().await;
        Mock::given(method("POST"))
            .and(path("/divoom_api"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 2, "ReturnMessage": "bad"
            })))
            .mount(&server)
            .await;

        let err = send_command_to_url(&url, &device_addr, &json!({ "Command": "X" }), DEVICE_TIMEOUT)
            .await
            .unwrap_err();
        assert!(err.contains("ReturnCode 2") && err.contains("bad"), "{err}");
    }

    #[tokio::test]
    async fn send_command_adds_local_token_for_that_ip_only() {
        let device = MockServer::start().await;
        let other = MockServer::start().await;
        for server in [&device, &other] {
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 0 })))
                .mount(server)
                .await;
        }
        let cmd = json!({ "Command": "Channel/GetAllConf" });

        set_local_token(&host(&device), Some(424242));
        send_command(&host(&device), &cmd).await.unwrap();
        send_command(&host(&other), &cmd).await.unwrap();
        set_local_token(&host(&device), None);
        send_command(&host(&device), &cmd).await.unwrap();

        let body = |r: &wiremock::Request| serde_json::from_slice::<Value>(&r.body).unwrap();
        let sent = device.received_requests().await.unwrap();
        assert_eq!(body(&sent[0])["LocalToken"], 424242);
        assert!(body(&sent[1]).get("LocalToken").is_none(), "token cleared");
        let sent_other = other.received_requests().await.unwrap();
        assert!(body(&sent_other[0]).get("LocalToken").is_none(), "other IP");
    }

    #[tokio::test]
    async fn send_command_fails_on_device_error_code() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error_code": 1 })))
            .mount(&server)
            .await;

        let err = send_command(&host(&server), &json!({ "Command": "X" }))
            .await
            .unwrap_err();
        assert!(err.contains("error_code 1"), "{err}");
    }

    #[tokio::test]
    async fn send_command_fails_on_http_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let err = send_command(&host(&server), &json!({})).await.unwrap_err();
        assert!(err.contains("500"), "{err}");
    }

    #[tokio::test]
    async fn send_command_fails_on_non_json_body() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server)
            .await;

        let err = send_command(&host(&server), &json!({})).await.unwrap_err();
        assert!(err.contains("parse"), "{err}");
    }

    #[tokio::test]
    async fn send_command_times_out() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "error_code": 0 }))
                    .set_delay(Duration::from_millis(300)),
            )
            .mount(&server)
            .await;

        let err = send_command_with_timeout(&host(&server), &json!({}), Duration::from_millis(50))
            .await
            .unwrap_err();
        let lower = err.to_ascii_lowercase();
        assert!(err.contains("Failed to send command"), "{err}");
        assert!(lower.contains("timed out") || lower.contains("timeout"), "{err}");
    }

    #[tokio::test]
    async fn discover_posts_to_find_device_endpoint() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Device/ReturnSameLANDevice"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ReturnMessage": "",
                "DeviceList": [{
                    "DeviceName": "Gate",
                    "DeviceId": 300038420,
                    "DevicePrivateIP": "10.0.0.100",
                    "DeviceMac": "a8032aff46b1",
                    "Hardware": 400
                }]
            })))
            .expect(1)
            .mount(&server)
            .await;

        let devices = discover_devices_at(&server.uri()).await.unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].device_type, "Times Gate");
        assert_eq!(devices[0].device_id, Some(300038420));
    }

    #[tokio::test]
    async fn discover_fails_on_cloud_return_code() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 1, "ReturnMessage": "oops"
            })))
            .mount(&server)
            .await;

        let err = discover_devices_at(&server.uri()).await.unwrap_err();
        assert!(err.contains("oops"), "{err}");
    }

    #[tokio::test]
    async fn get_5lcd_info_posts_documented_body() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Channel/Get5LcdInfoV2"))
            .and(body_json(json!({ "DeviceId": 300038420, "DeviceType": "LCD" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ReturnCode": 0,
                "ChannelType": 1,
                "LcdIndependence": 978,
                "LcdIndependenceList": [{
                    "LcdIndependence": 978,
                    "LcdList": [{ "LcdClockId": 625 }]
                }]
            })))
            .expect(1)
            .mount(&server)
            .await;

        let info = get_5lcd_info_at(&server.uri(), 300038420).await.unwrap();
        assert_eq!(info.lcd_independence, 978);
        assert_eq!(info.independence_list[0].lcd_list[0].lcd_clock_id, 625);
    }

    #[tokio::test]
    async fn dial_catalogues_post_device_and_lcd_type() {
        let server = MockServer::start().await;
        let body = json!({ "DeviceId": 300340539, "DeviceType": "LCD" });
        for (p, id) in [("/Channel/GetClockList", 1061), ("/Channel/Get5LcdClockListV2", 1527)] {
            Mock::given(method("POST"))
                .and(path(p))
                .and(body_json(&body))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "ReturnCode": 0,
                    "GroupList": [{ "ClockList": [{ "ClockId": id, "ClockName": "x" }] }]
                })))
                .expect(1)
                .mount(&server)
                .await;
        }
        assert_eq!(get_clock_list_at(&server.uri(), 300340539).await.unwrap()[0].clock_id, 1061);
        assert_eq!(get_whole_clock_list_at(&server.uri(), 300340539).await.unwrap()[0].clock_id, 1527);
    }

    #[tokio::test]
    async fn dial_catalogue_reports_cloud_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Channel/GetClockList"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({ "ReturnCode": 11, "ReturnMessage": "Token is not match" }),
            ))
            .mount(&server)
            .await;
        let err = get_clock_list_at(&server.uri(), 1).await.unwrap_err();
        assert!(err.contains("Token is not match"), "{err}");
    }
}
