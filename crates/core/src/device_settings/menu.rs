//! Settings stored in the DeviceSQL library.
//!
//! Row layouts documented by Chris Le in rbxport (GPL-2.0-or-later).

use crate::pdb::{device_string, read_device_string, COLOR_NAMES, MENU17, MENU18, PAGE_SIZE};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const HEADER: usize = 0x28;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Menu {
    pub categories: Vec<u16>,
    pub sorts: Vec<u16>,
    pub column: Option<u16>,
    pub colors: [String; 8],
    pub name: String,
    pub background: u8,
}

fn ordered(mut pairs: Vec<(u16, u16)>) -> Vec<u16> {
    pairs.sort_unstable();
    pairs.into_iter().map(|(_, item)| item).collect()
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            categories: ordered(
                MENU17
                    .iter()
                    .filter(|r| r[3] != 0 && r[2] & 0x100 == 0)
                    .map(|r| (r[3], r[0]))
                    .collect(),
            ),
            sorts: ordered(
                MENU18
                    .iter()
                    .filter(|r| r[2] & 1 == 0 && r[2] >> 8 != 0)
                    .map(|r| (r[2] >> 8, r[0]))
                    .collect(),
            ),
            column: MENU18.iter().find(|r| r[2] & 2 != 0).map(|r| r[0]),
            colors: COLOR_NAMES.map(str::to_owned),
            name: String::new(),
            background: 0,
        }
    }
}

fn word(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn dword(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn put_word(b: &mut [u8], at: usize, value: usize) {
    b[at..at + 2].copy_from_slice(&(value as u16).to_le_bytes());
}

struct Page {
    start: usize,
    rows: Vec<(usize, usize)>,
    deleted: std::collections::HashSet<usize>,
}

fn pages(bytes: &[u8], kind: u32) -> Result<Vec<Page>> {
    ensure!(
        bytes.len() >= PAGE_SIZE && dword(bytes, 4) as usize == PAGE_SIZE,
        "Invalid PDB header"
    );
    let count = dword(bytes, 8) as usize;
    ensure!(count <= (PAGE_SIZE - 0x1c) / 16, "Invalid table count");
    let entry = (0..count)
        .map(|i| 0x1c + i * 16)
        .find(|&at| dword(bytes, at) == kind)
        .context("Missing settings table")?;
    let mut index = dword(bytes, entry + 8) as usize;
    let last = dword(bytes, entry + 12) as usize;
    let mut result = Vec::new();
    let mut visited = std::collections::HashSet::new();
    loop {
        ensure!(
            index > 0 && index < bytes.len() / PAGE_SIZE && visited.insert(index),
            "Invalid page chain"
        );
        let start = index * PAGE_SIZE;
        let page = &bytes[start..start + PAGE_SIZE];
        ensure!(dword(page, 8) == kind, "Unexpected page table");
        if page[0x1b] & 0x40 == 0 {
            let count = usize::from(word(page, 0x18) & 0x1fff);
            let used = usize::from(word(page, 0x1e));
            let free = usize::from(word(page, 0x1c));
            ensure!(
                HEADER + used + free + count * 2 + count.div_ceil(16) * 4 == PAGE_SIZE,
                "Unsupported page heap"
            );
            let mut rows = Vec::new();
            let mut deleted = std::collections::HashSet::new();
            for i in 0..count {
                let base = PAGE_SIZE - i / 16 * 36;
                let slot = base - 6 - i % 16 * 2;
                // Inactive slots still delimit the heap and must follow shifted rows.
                if word(page, base - 4) & (1 << (i % 16)) == 0 {
                    deleted.insert(slot);
                }
                let offset = usize::from(word(page, slot));
                ensure!(offset < used, "Invalid row offset");
                rows.push((offset, slot));
            }
            rows.sort_unstable();
            ensure!(
                rows.windows(2).all(|p| p[0].0 < p[1].0),
                "Duplicate row offset"
            );
            result.push(Page {
                start,
                rows,
                deleted,
            });
        }
        if index == last {
            break;
        }
        index = dword(page, 0x0c) as usize;
    }
    Ok(result)
}

fn row_end(page: &[u8], rows: &[(usize, usize)], i: usize) -> usize {
    HEADER
        + rows
            .get(i + 1)
            .map_or(usize::from(word(page, 0x1e)), |r| r.0)
}

fn string_end(row: &[u8], at: usize) -> Result<usize> {
    let h = *row.get(at).context("Missing string")?;
    let len = if h & 1 != 0 {
        usize::from(h >> 1)
    } else {
        ensure!(
            matches!(h, 0x40 | 0x90) && at + 4 <= row.len(),
            "Invalid string header"
        );
        usize::from(word(row, at + 1))
    };
    ensure!(len > 0 && at + len <= row.len(), "Invalid string length");
    Ok(at + len)
}

fn name_offset(row: &[u8]) -> Result<usize> {
    let version = string_end(row, 12)? + 2;
    string_end(row, version)
}

fn decode(row: &[u8], at: usize) -> Result<String> {
    string_end(row, at)?;
    read_device_string(row, at).context("Invalid settings string")
}

fn replace_string(row: &mut Vec<u8>, at: usize, value: &str) -> Result<()> {
    let end = string_end(row, at)?;
    let encoded = device_string(value);
    ensure!(
        read_device_string(&encoded, 0).as_deref() == Some(value),
        "Settings string is too long"
    );
    if decode(row, at)? == value {
        return Ok(());
    }
    // Preserve bytes beyond the encoded string, including row-specific trailing data.
    if row[end..].iter().all(|&b| b == 0) {
        let new_len = row.len().max((at + encoded.len()).next_multiple_of(4));
        row.truncate(at);
        row.extend(encoded);
        row.resize(new_len, 0);
    } else {
        row.splice(at..end, encoded);
        row.resize(row.len().next_multiple_of(4), 0);
    }
    Ok(())
}

impl Menu {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let mut menu = Self {
            column: None,
            ..Default::default()
        };
        let mut categories = Vec::new();
        let mut sorts = Vec::new();

        let mut colors = [false; 8];
        let mut properties = false;
        for kind in [6, 17, 18, 19] {
            for p in pages(bytes, kind)? {
                let page = &bytes[p.start..p.start + PAGE_SIZE];
                for (i, &(offset, slot)) in p.rows.iter().enumerate() {
                    if p.deleted.contains(&slot) {
                        continue;
                    }
                    let row = &page[HEADER + offset..row_end(page, &p.rows, i)];
                    ensure!(row.len() >= 8, "Short settings row");
                    match kind {
                        6 => {
                            let id = usize::from(row[5]);
                            if (1..=8).contains(&id) {
                                ensure!(!colors[id - 1], "Duplicate color");
                                colors[id - 1] = true;
                                menu.colors[id - 1] = decode(row, 8)?;
                            }
                        }
                        17 => {
                            if row[5] & 1 == 0 && word(row, 6) != 0 {
                                categories.push((word(row, 6), word(row, 0)));
                            }
                        }
                        18 => {
                            if row[4] & 1 == 0 && row[5] != 0 {
                                sorts.push((u16::from(row[5]), word(row, 0)));
                            }
                            if row[4] & 2 != 0 {
                                ensure!(menu.column.is_none(), "Multiple info columns");
                                menu.column = Some(word(row, 0));
                            }
                        }
                        19 => {
                            ensure!(!properties && row.len() >= 12, "Invalid device properties");
                            properties = true;
                            menu.background = row[9];
                            menu.name = decode(row, name_offset(row)?)?;
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        ensure!(
            colors.iter().all(|v| *v) && properties,
            "Missing device settings"
        );
        menu.categories = ordered(categories);
        menu.sorts = ordered(sorts);
        Ok(menu)
    }

    pub fn patch(&self, bytes: &mut [u8]) -> Result<()> {
        ensure!(
            [4, 17, 19, 20, 24]
                .iter()
                .all(|i| self.categories.contains(i)),
            "Missing mandatory category"
        );
        ensure!(
            [25, 26].iter().all(|i| self.sorts.contains(i)),
            "Missing mandatory sort"
        );
        let mut copy = bytes.to_vec();
        let old = Self::read(bytes)?;
        for kind in [6, 17, 18, 19] {
            for p in pages(&copy, kind)? {
                let page = &mut copy[p.start..p.start + PAGE_SIZE];
                // Walk backwards so earlier offsets remain valid when later rows grow.
                for (i, &(offset, slot)) in p.rows.iter().enumerate().rev() {
                    if p.deleted.contains(&slot) {
                        continue;
                    }
                    let start = HEADER + offset;
                    let end = row_end(page, &p.rows, i);
                    let mut row = page[start..end].to_vec();
                    let item = word(&row, 0);
                    match kind {
                        6 => {
                            let id = usize::from(row[5]);
                            if (1..=8).contains(&id) {
                                replace_string(&mut row, 8, &self.colors[id - 1])?;
                            }
                        }
                        17 if self.categories != old.categories => {
                            let order = self
                                .categories
                                .iter()
                                .position(|&id| id == item)
                                .map_or(0, |i| i + 1);
                            row[5] = (row[5] & !1) | u8::from(order == 0);
                            put_word(&mut row, 6, order);
                        }
                        18 => {
                            if self.sorts != old.sorts {
                                let order = self
                                    .sorts
                                    .iter()
                                    .position(|&id| id == item)
                                    .map_or(0, |i| i + 1);
                                ensure!(order <= 255, "Too many sorts");
                                row[4] = (row[4] & !1) | u8::from(order == 0);
                                row[5] = order as u8;
                            }
                            if self.column != old.column {
                                row[4] = (row[4] & !2) | (u8::from(self.column == Some(item)) << 1);
                            }
                        }
                        19 => {
                            row[9] = self.background;
                            let at = name_offset(&row)?;
                            replace_string(&mut row, at, &self.name)?;
                        }
                        _ => (),
                    }
                    let used = HEADER + usize::from(word(page, 0x1e));
                    let free = usize::from(word(page, 0x1c));
                    let new_end = start + row.len();
                    ensure!(new_end <= end + free, "Settings page is full");
                    page.copy_within(end..used, new_end);
                    page[start..new_end].copy_from_slice(&row);
                    let new_used = used - end + new_end;
                    if new_used < used {
                        page[new_used..used].fill(0);
                    }
                    put_word(page, 0x1e, new_used - HEADER);
                    put_word(page, 0x1c, free + end - new_end);
                    for &(_, slot) in &p.rows[i + 1..] {
                        let current = usize::from(word(page, slot));
                        put_word(page, slot, current + new_end - end);
                    }
                }
            }
        }
        ensure!(Self::read(&copy)? == *self, "Unsupported menu selection");
        bytes.copy_from_slice(&copy);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdb::Database;

    #[test]
    fn settings_round_trip() {
        let mut bytes = Database::default().to_bytes();
        let mut menu = Menu::default();
        assert_eq!(Menu::read(&bytes).unwrap(), menu);
        menu.name = "USB".into();
        menu.colors[0] = "Красный".into();
        menu.colors[1] = "R".into();
        menu.categories.reverse();
        menu.sorts.reverse();
        menu.column = Some(2);
        menu.background = 3;
        menu.patch(&mut bytes).unwrap();
        assert_eq!(Menu::read(&bytes).unwrap(), menu);
        let before = bytes.clone();
        menu.categories.clear();
        assert!(menu.patch(&mut bytes).is_err());
        assert_eq!(bytes, before);
    }
}
