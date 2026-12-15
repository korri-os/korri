//! The test client's read of a plain HTTP answer.
use super::*;

pub(super) async fn read_plain_test_response(
    mut response: reqwest::Response,
) -> Result<RpcResponse, UpstreamError> {
    let status = response.status();
    if !status.is_success() {
        return Err(UpstreamError::Http(status.as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_NATIVE_RPC_RESPONSE_BYTES as u64)
    {
        return Err(UpstreamError::Wire(
            "native response exceeds the size limit".into(),
        ));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| UpstreamError::Wire("native response body could not be read".into()))?
    {
        if body.len().saturating_add(chunk.len()) > MAX_NATIVE_RPC_RESPONSE_BYTES {
            return Err(UpstreamError::Wire(
                "native response exceeds the size limit".into(),
            ));
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body)
        .map_err(|_| UpstreamError::Wire("native response is invalid JSON".into()))
}
