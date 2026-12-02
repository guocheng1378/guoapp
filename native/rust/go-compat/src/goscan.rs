//! Go fmt 扫描器（fmt/scan.go）的最小对齐层。
//!
//! 只覆盖迁移单元用到的子集：字面量匹配、格式空格、`%d` 动词。
//! 语义按 go1.27 源码逐条对齐（SkipSpace 的 '\r\n' 报错、notEOF、
//! scanNumber 至少一位数字、ParseInt 溢出报错等），由各单元的
//! diff / fuzz 用例端到端覆盖。

/// fmt/scan.go isSpace：\t\n\v\f\r、空格及 Unicode 空白集合。
pub fn is_scan_space(c: char) -> bool {
    matches!(c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{85}' | '\u{a0}' | '\u{1680}'
        | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}

/// 扫描状态：按 rune 前进，支持一步回退（Go 的 getRune/UnreadRune）。
pub struct ScanState {
    chars: Vec<char>,
    pos: usize,
}

impl ScanState {
    pub fn new(s: &str) -> Self {
        Self { chars: s.chars().collect(), pos: 0 }
    }

    pub fn get_rune(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    pub fn unread(&mut self) {
        self.pos = self.pos.saturating_sub(1);
    }

    /// SkipSpace：跳过空白；'\r\n' 视作换行报错；孤立 '\n' 报错（nlIsSpace=false）。
    pub fn skip_space(&mut self) -> Result<(), ()> {
        loop {
            match self.get_rune() {
                None => return Ok(()),
                Some('\r') => {
                    if self.peek_is('\n') {
                        continue; // 下一轮读到 '\n' → 报错
                    }
                    continue; // 孤立 '\r' 是空白
                }
                Some('\n') => return Err(()),
                Some(c) if is_scan_space(c) => continue,
                Some(_) => {
                    self.unread();
                    return Ok(());
                }
            }
        }
    }

    pub fn peek_is(&mut self, target: char) -> bool {
        let r = self.get_rune();
        let ok = r == Some(target);
        if r.is_some() {
            self.unread();
        }
        ok
    }

    /// scanInt（%d，base 10）：SkipSpace → notEOF → 可选 +/- → 至少一位数字
    /// → ParseInt 溢出报错。
    pub fn scan_int(&mut self) -> Option<i64> {
        self.skip_space().ok()?;
        // notEOF：EOF → io.EOF 错误
        self.get_rune()?;
        self.unread();
        let mut tok = String::new();
        match self.get_rune() {
            Some(c @ ('+' | '-')) => tok.push(c),
            Some(_) => self.unread(),
            None => {}
        }
        // scanNumber：notEOF + 至少一位数字
        self.get_rune()?;
        self.unread();
        let mut any = false;
        loop {
            match self.get_rune() {
                Some(c) if c.is_ascii_digit() => {
                    tok.push(c);
                    any = true;
                }
                Some(_) => {
                    self.unread();
                    break;
                }
                None => break,
            }
        }
        if !any {
            return None; // expected integer
        }
        tok.parse::<i64>().ok() // 溢出 → 错误
    }

    /// advance 对字面量的匹配：EOF → 失败（mustReadRune），不匹配 → 失败。
    pub fn match_literal(&mut self, expect: char) -> Result<(), ()> {
        match self.get_rune() {
            None => Err(()),
            Some(c) if c == expect => Ok(()),
            Some(_) => {
                self.unread();
                Err(())
            }
        }
    }

    /// advance 对格式空格的匹配：输入须有至少一个空白（非 '\n'）或 EOF；
    /// 输入 '\n' 报错；随后吞掉连续空白（'\n' 除外）并回退。
    pub fn match_format_space(&mut self) -> Result<(), ()> {
        let inputc = self.get_rune();
        match inputc {
            None => return Ok(()), // EOF：交给后续动词的 notEOF 报错
            Some(c) if !is_scan_space(c) => return Err(()), // expected space in input
            Some('\n') => return Err(()), // newline in input does not match format
            Some(_) => {}
        }
        let mut inputc = inputc;
        while inputc.is_some_and(|c| is_scan_space(c) && c != '\n') {
            inputc = self.get_rune();
        }
        if inputc.is_some() {
            self.unread();
        }
        Ok(())
    }
}
