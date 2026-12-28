//! 计划正文末尾「执行节点」小节：定位小节、解析任务列表、改单个节点标记与统计进度。
//!
//! 只认最后一个「执行节点」标题之后的任务列表，其他小节里的复选框（如验收清单）不算节点。

use std::ops::Range;

const SECTION_TITLE: &str = "执行节点";

/// 格式不符时附在错误后，告诉模型应怎样写。
pub const FORMAT_HINT: &str =
    "请在正文最后写「## 执行节点」小节，节点写成「- [ ] 步骤」形式的任务列表";

/// 执行节点状态；完成与跳过都算已处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Pending,
    InProgress,
    Done,
    Skipped,
}

impl StepStatus {
    fn from_marker(marker: u8) -> Option<Self> {
        match marker {
            b' ' => Some(Self::Pending),
            b'~' => Some(Self::InProgress),
            b'x' | b'X' => Some(Self::Done),
            b'-' => Some(Self::Skipped),
            _ => None,
        }
    }

    fn marker(self) -> u8 {
        match self {
            Self::Pending => b' ',
            Self::InProgress => b'~',
            Self::Done => b'x',
            Self::Skipped => b'-',
        }
    }

    /// 解析工具参数里的状态名。
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "pending" => Some(Self::Pending),
            "in_progress" => Some(Self::InProgress),
            "done" => Some(Self::Done),
            "skipped" => Some(Self::Skipped),
            _ => None,
        }
    }

    pub fn settled(self) -> bool {
        matches!(self, Self::Done | Self::Skipped)
    }
}

/// 一个执行节点；`marker_offset` 是方括号内状态字符在正文中的字节位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub status: StepStatus,
    pub text: String,
    marker_offset: usize,
}

struct Line<'a> {
    start: usize,
    text: &'a str,
}

fn lines(body: &str) -> impl Iterator<Item = Line<'_>> {
    let mut start = 0;
    body.split_inclusive('\n').map(move |text| {
        let line = Line { start, text };
        start += text.len();
        line
    })
}

/// 围栏代码块开闭状态；收尾围栏须与开头同字符且不短于开头。
#[derive(Default)]
struct Fence {
    open: Option<(u8, usize)>,
}

impl Fence {
    /// 返回该行是否处于代码块内（含围栏行本身）。
    fn step(&mut self, line: &str) -> bool {
        let trimmed = line.trim_start();
        let first = trimmed.as_bytes().first().copied();
        let run = match first {
            Some(ch @ (b'`' | b'~')) => {
                let count = trimmed.bytes().take_while(|b| *b == ch).count();
                (count >= 3).then_some((ch, count))
            }
            _ => None,
        };
        match (self.open, run) {
            (Some((ch, len)), Some((close, count))) if close == ch && count >= len => {
                self.open = None;
                true
            }
            (Some(_), _) => true,
            (None, Some(run)) => {
                self.open = Some(run);
                true
            }
            (None, None) => false,
        }
    }
}

/// 行首缩进宽度；制表符按 CommonMark 补到 4 的倍数。
fn indent_width(line: &str) -> usize {
    line.bytes()
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .fold(0, |width, b| {
            if b == b'\t' {
                width + 4 - width % 4
            } else {
                width + 1
            }
        })
}

/// ATX 标题的级别与文字；不是标题时返回空。
fn heading(line: &str) -> Option<(usize, &str)> {
    // 缩进 4 格及以上是缩进代码块或列表内容，其中的 `#` 行不是小节标题
    if indent_width(line) > 3 {
        return None;
    }
    let trimmed = line.trim_start();
    let level = trimmed.bytes().take_while(|b| *b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &trimmed[level..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t', '\r', '\n']) {
        return None;
    }
    Some((level, rest.trim().trim_end_matches('#').trim_end()))
}

/// 定位节点区：最后一个「执行节点」标题之后到文末，且之后不能再有同级或更高级的标题。
pub fn locate_steps_section(body: &str) -> Result<Range<usize>, String> {
    let mut fence = Fence::default();
    let mut headings = Vec::new();
    for line in lines(body) {
        if fence.step(line.text) {
            continue;
        }
        if let Some((level, text)) = heading(line.text) {
            headings.push((level, text == SECTION_TITLE, line.start + line.text.len()));
        }
    }
    let Some(position) = headings.iter().rposition(|(_, is_steps, _)| *is_steps) else {
        return Err(format!("计划正文缺少「执行节点」小节；{FORMAT_HINT}"));
    };
    let (level, _, section_start) = headings[position];
    if headings[position + 1..]
        .iter()
        .any(|(next, _, _)| *next <= level)
    {
        return Err(format!("「执行节点」必须是正文最后一个小节；{FORMAT_HINT}"));
    }
    Ok(section_start..body.len())
}

/// 列表项后紧跟的复选框；返回状态字符相对行首的偏移。
fn checkbox(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start().len();
    let item = &line[indent..];
    let bytes = item.as_bytes();
    let marker_len = match bytes.first()? {
        b'-' | b'*' | b'+' => 1,
        b'0'..=b'9' => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            match bytes.get(digits) {
                Some(b'.' | b')') => digits + 1,
                _ => return None,
            }
        }
        _ => return None,
    };
    let after_marker = &item[marker_len..];
    let rest = after_marker.trim_start_matches([' ', '\t']);
    if rest.len() == after_marker.len() {
        return None;
    }
    let rest_bytes = rest.as_bytes();
    if rest_bytes.len() < 3 || rest_bytes[0] != b'[' || rest_bytes[2] != b']' {
        return None;
    }
    StepStatus::from_marker(rest_bytes[1])?;
    if rest_bytes.get(3).is_some_and(|b| !b.is_ascii_whitespace()) {
        return None;
    }
    Some(indent + marker_len + (after_marker.len() - rest.len()) + 1)
}

/// 解析节点区里的任务列表；格式不符或一个节点都没有时返回可读错误。
pub fn parse_steps(body: &str) -> Result<Vec<Step>, String> {
    let section = locate_steps_section(body)?;
    let mut fence = Fence::default();
    let mut steps = Vec::new();
    for line in lines(&body[section.clone()]) {
        if fence.step(line.text) {
            continue;
        }
        let Some(offset) = checkbox(line.text) else {
            continue;
        };
        let marker_offset = section.start + line.start + offset;
        let status = StepStatus::from_marker(body.as_bytes()[marker_offset])
            .expect("checkbox 已校验状态字符");
        steps.push(Step {
            status,
            text: line.text[offset + 2..].trim().to_string(),
            marker_offset,
        });
    }
    if steps.is_empty() {
        return Err(format!("「执行节点」小节里没有任务列表；{FORMAT_HINT}"));
    }
    Ok(steps)
}

/// 把第 `index` 个节点（从 1 开始）改成 `status`，其余字节保持不变。
pub fn set_step_status(body: &str, index: usize, status: StepStatus) -> Result<String, String> {
    let steps = parse_steps(body)?;
    let step = index
        .checked_sub(1)
        .and_then(|position| steps.get(position))
        .ok_or_else(|| format!("执行节点 {index} 不存在，共 {} 个节点", steps.len()))?;
    let mut bytes = body.as_bytes().to_vec();
    bytes[step.marker_offset] = status.marker();
    Ok(String::from_utf8(bytes).expect("只替换了 ASCII 状态字符"))
}

/// 已处理（完成或跳过）的节点数与节点总数；格式不符时返回空。
pub fn progress(body: &str) -> Option<(usize, usize)> {
    let steps = parse_steps(body).ok()?;
    let done = steps.iter().filter(|step| step.status.settled()).count();
    Some((done, steps.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "# 目标\n\n修复预览。\n\n## 验收方式\n\n- [ ] 预览时间正确\n\n## 执行节点\n\n- [ ] 读代码\n- [~] 改实现\n  - [x] 子步骤\n1. [X] 补测试\n* [-] 改文档\n";

    #[test]
    fn parses_only_the_trailing_steps_section() {
        let steps = parse_steps(BODY).unwrap();
        let summary: Vec<_> = steps
            .iter()
            .map(|step| (step.status, step.text.as_str()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (StepStatus::Pending, "读代码"),
                (StepStatus::InProgress, "改实现"),
                (StepStatus::Done, "子步骤"),
                (StepStatus::Done, "补测试"),
                (StepStatus::Skipped, "改文档"),
            ]
        );
        assert_eq!(progress(BODY), Some((3, 5)));
    }

    #[test]
    fn ignores_code_blocks_and_non_checkbox_items() {
        let body = "## 执行节点\n\n```md\n## 其他\n- [ ] 代码里的\n```\n- 普通列表\n- [ ]紧贴文字\n- [?] 未知标记\n-[ ] 缺空格\n- [ ] 真节点\n";
        let steps = parse_steps(body).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].text, "真节点");
    }

    #[test]
    fn rejects_missing_or_non_trailing_section() {
        assert!(parse_steps("# 目标\n- [ ] 步骤\n")
            .unwrap_err()
            .contains("缺少「执行节点」"));
        assert!(parse_steps("## 执行节点\n- [ ] 步骤\n## 暂缓\n")
            .unwrap_err()
            .contains("最后一个小节"));
        assert!(parse_steps("## 执行节点\n- [ ] 步骤\n# 附录\n")
            .unwrap_err()
            .contains("最后一个小节"));
        assert!(parse_steps("## 执行节点\n\n没有列表\n")
            .unwrap_err()
            .contains("没有任务列表"));
    }

    #[test]
    fn deeply_indented_hash_lines_are_not_headings() {
        let body = "## 执行节点\n- [ ] 写脚本\n\n    # 安装依赖\n    npm install\n- [ ] 补测试\n\t# 制表符缩进\n";
        assert_eq!(progress(body), Some((0, 2)));
        assert!(parse_steps("## 执行节点\n- [ ] 步骤\n   ## 暂缓\n")
            .unwrap_err()
            .contains("最后一个小节"));
    }

    #[test]
    fn allows_deeper_headings_inside_the_section() {
        let body = "## 执行节点\n### 后端\n- [ ] 改接口\n### 前端\n- [x] 改页面\n";
        assert_eq!(progress(body), Some((1, 2)));
    }

    #[test]
    fn uses_the_last_steps_heading() {
        let body = "## 执行节点\n- [ ] 旧\n## 执行节点\n- [ ] 新\n";
        let steps = parse_steps(body).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].text, "新");
    }

    #[test]
    fn set_status_only_changes_the_marker() {
        let updated = set_step_status(BODY, 1, StepStatus::Done).unwrap();
        assert_eq!(updated, BODY.replacen("- [ ] 读代码", "- [x] 读代码", 1));
        let skipped = set_step_status(BODY, 4, StepStatus::Skipped).unwrap();
        assert!(skipped.contains("1. [-] 补测试"));
        assert!(skipped.contains("- [ ] 预览时间正确"));
    }

    #[test]
    fn set_status_rejects_out_of_range_index() {
        assert!(set_step_status(BODY, 0, StepStatus::Done)
            .unwrap_err()
            .contains("共 5 个节点"));
        assert!(set_step_status(BODY, 6, StepStatus::Done)
            .unwrap_err()
            .contains("执行节点 6 不存在"));
    }

    #[test]
    fn status_names_map_to_markers() {
        assert_eq!(
            StepStatus::from_name("in_progress"),
            Some(StepStatus::InProgress)
        );
        assert_eq!(StepStatus::from_name("unknown"), None);
        assert!(StepStatus::Skipped.settled());
        assert!(!StepStatus::InProgress.settled());
    }
}
