//! Chat Completions 的 SSE 切分：只处理 data 字段与 `[DONE]`，不引入通用 SSE 库。

/// 增量解码器：HTTP 分包可能拆开一行，先缓存在内部再按空行切事件
#[derive(Debug, Default)]
pub struct SseDecoder {
    buffer: Vec<u8>,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加一段字节，返回已经完整的 data 载荷（含 `[DONE]`）
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some((index, sep_len)) = find_boundary(&self.buffer) {
            let raw = self.buffer.drain(..index + sep_len).collect::<Vec<_>>();
            if let Some(data) = parse_event(&raw[..index]) {
                events.push(data);
            }
        }
        events
    }

    /// 流结束时冲掉末尾没有空行的残留事件
    pub fn finish(&mut self) -> Vec<String> {
        if self.buffer.is_empty() {
            return Vec::new();
        }
        let raw = std::mem::take(&mut self.buffer);
        parse_event(&raw).into_iter().collect()
    }
}

fn find_boundary(buffer: &[u8]) -> Option<(usize, usize)> {
    if let Some(index) = find_slice(buffer, b"\r\n\r\n") {
        return Some((index, 4));
    }
    find_slice(buffer, b"\n\n").map(|index| (index, 2))
}

fn find_slice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn parse_event(raw: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(raw);
    let mut data_lines = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
        }
    }
    if data_lines.is_empty() {
        None
    } else {
        Some(data_lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_complete_events() {
        let mut decoder = SseDecoder::new();
        let events = decoder.push(b"data: {\"a\":1}\n\ndata: [DONE]\n\n");
        assert_eq!(events, vec!["{\"a\":1}".to_string(), "[DONE]".to_string()]);
        assert!(decoder.finish().is_empty());
    }

    #[test]
    fn waits_for_split_packets() {
        let mut decoder = SseDecoder::new();
        assert!(decoder.push(b"data: {\"hel").is_empty());
        let events = decoder.push(b"lo\":true}\n\n");
        assert_eq!(events, vec!["{\"hello\":true}".to_string()]);
    }

    #[test]
    fn accepts_crlf_and_comment_lines() {
        let mut decoder = SseDecoder::new();
        let events = decoder.push(b": keep-alive\r\ndata: {\"ok\":true}\r\n\r\n");
        assert_eq!(events, vec!["{\"ok\":true}".to_string()]);
    }

    #[test]
    fn joins_multiline_data() {
        let mut decoder = SseDecoder::new();
        let events = decoder.push(b"data: hello\ndata: world\n\n");
        assert_eq!(events, vec!["hello\nworld".to_string()]);
    }

    #[test]
    fn finish_flushes_unterminated_event() {
        let mut decoder = SseDecoder::new();
        assert!(decoder.push(b"data: tail").is_empty());
        assert_eq!(decoder.finish(), vec!["tail".to_string()]);
    }
}
