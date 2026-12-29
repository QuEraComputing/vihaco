// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use eyre::{Result, ensure, eyre};

pub(crate) fn put(dst: &mut Vec<u8>, n: u32) {
    dst.extend(n.to_le_bytes())
}
pub(crate) fn size(dst: &mut Vec<u8>, n: usize) -> Result<()> {
    put(dst, n.try_into()?);
    Ok(())
}
pub(crate) fn string(dst: &mut Vec<u8>, s: &str) -> Result<()> {
    size(dst, s.len())?;
    dst.extend(s.as_bytes());
    Ok(())
}

pub(crate) struct Input<'a> {
    rest: &'a [u8],
}

impl<'a> Input<'a> {
    pub fn new(rest: &'a [u8]) -> Self {
        Self { rest }
    }
    pub fn rest(&self) -> &'a [u8] {
        self.rest
    }

    pub fn cut(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, rest) = self
            .rest
            .split_at_checked(n)
            .ok_or_else(|| eyre!("short field"))?;
        self.rest = rest;
        Ok(head)
    }
    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.cut(1)?[0])
    }
    pub fn word(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.cut(4)?.try_into()?))
    }
    pub fn long(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.cut(8)?.try_into()?))
    }
    pub fn text(&mut self) -> Result<&'a str> {
        let len = usize::try_from(self.word()?)?;
        Ok(std::str::from_utf8(self.cut(len)?)?)
    }
    pub fn count(&mut self, resource: &str, limit: u32) -> Result<u32> {
        let n = self.word()?;
        ensure!(n <= limit, "{resource} count {n} exceeds limit {limit}");
        Ok(n)
    }
    pub fn list<T>(
        &mut self,
        resource: &str,
        limit: u32,
        mut read: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let n = usize::try_from(self.count(resource, limit)?)?;
        ensure!(n <= self.rest.len(), "count exceeds remaining input");
        // Avoid allocating an entire table before validating its first entry.
        let mut items = Vec::new();
        for _ in 0..n {
            let item = read(self)?;
            items.try_reserve(1)?;
            items.push(item);
        }
        Ok(items)
    }
}
