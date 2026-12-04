//! Offline GF(2) linear XOR-mask solver for RDNA2 `SW_64KB_*_X` texture tiles.
//!
//! Given `(x, y, offset)` samples within a 64 KiB (16-bit address) micro-tile,
//! every output offset bit `k in 0..16` is modeled as a linear XOR combination
//! of coordinate bits `x[0..8]` and `y[0..8]` (plus an optional constant bit):
//!
//!   offset_bit[k] = parity(row_mask[k] & packed_xy) ^ const_bit[k]
//!
//! Gaussian elimination over GF(2) recovers the exact 16-row bit-matrix and
//! verifies zero residual against every provided sample.

/// One coordinate-to-tile-offset observation within a 64 KiB tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileSample {
    pub x: u16,
    pub y: u16,
    pub offset: u16,
}

/// Recovered 16-bit GF(2) XOR mapping from `(x[0..8], y[0..8])` to tile offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XorMatrix {
    /// For output bit `k` (`0..16`), bits `0..8` select `x` bits and bits
    /// `8..16` select `y` bits.
    pub xy_masks: [u16; 16],
    /// Optional constant XOR bit per output bit `k` (`0..16`).
    pub const_mask: u16,
}

impl XorMatrix {
    /// Evaluates the recovered XOR matrix on `(x, y)`.
    pub fn eval(&self, x: u16, y: u16) -> u16 {
        let xy = (x & 0xFF) | ((y & 0xFF) << 8);
        let mut out = 0u16;
        for bit in 0..16usize {
            let parity = ((self.xy_masks[bit] & xy).count_ones() as u16) & 1;
            let c = (self.const_mask >> bit) & 1;
            out |= (parity ^ c) << bit;
        }
        out
    }

    /// Formats the recovered matrix as a readable bit table for `darner-formats`.
    pub fn format_table(&self) -> String {
        let mut s = String::new();
        for bit in 0..16usize {
            let xm = self.xy_masks[bit] & 0xFF;
            let ym = (self.xy_masks[bit] >> 8) & 0xFF;
            let c = (self.const_mask >> bit) & 1;
            s.push_str(&format!(
                "out[{bit:02}] = x_mask=0x{xm:02x} ^ y_mask=0x{ym:02x} ^ {c}\n"
            ));
        }
        s
    }
}

fn parse_u16_auto(tok: &str) -> Result<u16, String> {
    let t = tok.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).map_err(|_| format!("invalid hex u16 `{t}`"))
    } else {
        t.parse::<u16>().map_err(|_| format!("invalid u16 `{t}`"))
    }
}

/// Parses CSV lines of the form `x,y,offset` (comments starting with `#` ignored).
pub fn parse_samples_csv(csv: &str) -> Result<Vec<TileSample>, String> {
    let mut out = Vec::new();
    for (idx, line) in csv.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split(',').collect();
        if parts.len() != 3 {
            return Err(format!("line {}: expected `x,y,offset`", idx + 1));
        }
        out.push(TileSample {
            x: parse_u16_auto(parts[0])?,
            y: parse_u16_auto(parts[1])?,
            offset: parse_u16_auto(parts[2])?,
        });
    }
    Ok(out)
}

/// Solves a 17-variable GF(2) linear system (`x[0..8]`, `y[0..8]`, constant `1`)
/// for one output bit across all samples.
fn solve_single_bit(samples: &[TileSample], out_bit: usize) -> Result<(u16, bool), String> {
    // Each row stores 17 variable bits in bits 0..17 and the RHS target bit in bit 17.
    const VARS: usize = 17;
    const RHS_BIT: u32 = 1 << VARS;
    let mut rows: Vec<u32> = samples
        .iter()
        .map(|s| {
            let xy = u32::from((s.x & 0xFF) | ((s.y & 0xFF) << 8));
            let const_col = 1u32 << 16;
            let rhs = u32::from((s.offset >> out_bit) & 1) << VARS;
            xy | const_col | rhs
        })
        .collect();

    let mut pivot_row = 0usize;
    let mut pivot_cols = [None; VARS];
    for col in 0..VARS {
        let mask = 1u32 << col;
        let Some(found) = (pivot_row..rows.len()).find(|&r| rows[r] & mask != 0) else {
            continue;
        };
        rows.swap(pivot_row, found);
        let prow = rows[pivot_row];
        for (r, row) in rows.iter_mut().enumerate() {
            if r != pivot_row && (*row & mask != 0) {
                *row ^= prow;
            }
        }
        pivot_cols[col] = Some(pivot_row);
        pivot_row += 1;
        if pivot_row == rows.len() {
            break;
        }
    }

    // Check consistency: any row with zero LHS and RHS == 1 is inconsistent (non-linear).
    let lhs_mask = RHS_BIT - 1;
    for &row in &rows[pivot_row..] {
        if (row & lhs_mask) == 0 && (row & RHS_BIT) != 0 {
            return Err(format!(
                "output bit {out_bit} is inconsistent with a pure GF(2) linear XOR layout"
            ));
        }
    }

    let mut xy_mask = 0u16;
    let mut c_bit = false;
    for col in 0..VARS {
        if let Some(r) = pivot_cols[col] {
            let val = (rows[r] & RHS_BIT) != 0;
            if val {
                if col < 16 {
                    xy_mask |= 1u16 << col;
                } else {
                    c_bit = true;
                }
            }
        }
    }
    Ok((xy_mask, c_bit))
}

/// Recovers the 16-bit XOR address matrix from `samples` and verifies exactness.
pub fn solve_tile_xor(samples: &[TileSample]) -> Result<XorMatrix, String> {
    if samples.len() < 17 {
        return Err(format!(
            "need at least 17 linearly independent samples to determine 16-bit XOR masks (got {})",
            samples.len()
        ));
    }
    let mut xy_masks = [0u16; 16];
    let mut const_mask = 0u16;
    for bit in 0..16usize {
        let (mask, c) = solve_single_bit(samples, bit)?;
        xy_masks[bit] = mask;
        if c {
            const_mask |= 1u16 << bit;
        }
    }
    let mat = XorMatrix {
        xy_masks,
        const_mask,
    };
    for s in samples {
        let got = mat.eval(s.x, s.y);
        if got != s.offset {
            return Err(format!(
                "verification mismatch at ({}, {}): expected 0x{:04x}, got 0x{:04x}",
                s.x, s.y, s.offset, got
            ));
        }
    }
    Ok(mat)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Generates a synthetic RDNA2-style Morton + pipe/bank XOR swizzle.
    fn synthetic_rdna2_swizzle(x: u16, y: u16) -> u16 {
        let mut morton = 0u16;
        for b in 0..8u16 {
            morton |= ((x >> b) & 1) << (2 * b);
            morton |= ((y >> b) & 1) << (2 * b + 1);
        }
        // Fold upper y/x bits into pipe/bank bits (bits 8..12) as SW_64KB_*_X does.
        let pipe_xor = (((y >> 4) ^ (x >> 5)) & 0xF) << 8;
        morton ^ pipe_xor
    }

    #[test]
    fn recovers_exact_rdna2_morton_plus_bank_xor_matrix() {
        let mut samples = Vec::new();
        // Basis + origin + pseudo-random points guarantee full rank.
        samples.push(TileSample {
            x: 0,
            y: 0,
            offset: synthetic_rdna2_swizzle(0, 0),
        });
        for b in 0..8u16 {
            let x = 1u16 << b;
            samples.push(TileSample {
                x,
                y: 0,
                offset: synthetic_rdna2_swizzle(x, 0),
            });
            let y = 1u16 << b;
            samples.push(TileSample {
                x: 0,
                y,
                offset: synthetic_rdna2_swizzle(0, y),
            });
        }
        for i in 1..40u16 {
            let x = (i * 37) & 0xFF;
            let y = (i * 91) & 0xFF;
            samples.push(TileSample {
                x,
                y,
                offset: synthetic_rdna2_swizzle(x, y),
            });
        }
        let mat = solve_tile_xor(&samples).expect("exact GF(2) solve");
        for y in (0..256u16).step_by(7) {
            for x in (0..256u16).step_by(11) {
                assert_eq!(mat.eval(x, y), synthetic_rdna2_swizzle(x, y));
            }
        }
        assert!(mat.format_table().contains("out[08]"));
    }

    #[test]
    fn rejects_nonlinear_or_underdetermined_samples() {
        assert!(solve_tile_xor(&[TileSample { x: 0, y: 0, offset: 0 }]).is_err());

        // Inject a non-linear AND term (x & y) into bit 0: must fail consistency check.
        let mut bad = Vec::new();
        for y in 0..6u16 {
            for x in 0..6u16 {
                bad.push(TileSample {
                    x,
                    y,
                    offset: (x & y) & 1,
                });
            }
        }
        assert!(solve_tile_xor(&bad).is_err());
    }

    #[test]
    fn parses_decimal_and_hex_csv_samples() {
        let csv = "# comment\n0, 0, 0x0000\n1, 2, 0x0009\n";
        let s = parse_samples_csv(csv).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[1], TileSample { x: 1, y: 2, offset: 9 });
    }
}
