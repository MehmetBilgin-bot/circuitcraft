// Integer work whose results do not depend on the machine. The firmware runs
// it on the simulated chip, the tests run it on the host, and both must fill
// `out` with the same words.

pub const WORDS: usize = 40;

fn crc32(data: impl Iterator<Item = u8>) -> u32 {
    !data.fold(!0, |mut c, b| {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1));
        }
        c
    })
}

fn next(x: &mut u32) -> u32 {
    *x ^= *x << 13;
    *x ^= *x >> 17;
    *x ^= *x << 5;
    *x
}

fn sort(v: &mut [i16]) {
    // Shell sort: many short loads, stores and compares.
    let mut gap = v.len() / 2;
    while gap > 0 {
        for i in gap..v.len() {
            let mut j = i;
            while j >= gap && v[j - gap] > v[j] {
                v.swap(j - gap, j);
                j -= gap;
            }
        }
        gap /= 2;
    }
}

fn sqrt(v: u64) -> u32 {
    let (mut lo, mut hi) = (0u64, 1u64 << 32);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if mid * mid <= v { lo = mid } else { hi = mid }
    }
    lo as u32
}

struct Text<'a>(&'a mut [u8], usize);

impl core::fmt::Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for b in s.bytes() {
            *self.0.get_mut(self.1).ok_or(core::fmt::Error)? = b;
            self.1 += 1;
        }
        Ok(())
    }
}

fn collatz(n: u32) -> u32 {
    match n {
        1 => 0,
        n if n % 2 == 0 => 1 + collatz(n / 2),
        n => 1 + collatz(3 * n + 1),
    }
}

pub fn work(out: &mut [u32; WORDS]) {
    use core::fmt::Write;
    let mut seed = 0x1234_5678;
    let mut k = 0;
    let mut put = |v: u32| {
        out[k] = v;
        k += 1;
    };
    // Bytes.
    put(crc32(b"123456789".iter().copied()));
    put(crc32((0..500).map(|_| next(&mut seed) as u8)));
    // Signed halfwords.
    let mut v = [0i16; 100];
    v.iter_mut().for_each(|v| *v = next(&mut seed) as i16);
    sort(&mut v);
    put(v[0] as u32);
    put(v[50] as u32);
    put(v[99] as u32);
    put(crc32(v.iter().flat_map(|v| v.to_le_bytes())));
    // Division, 32 and 64 bits, both signs.
    let (mut a, mut b, mut c, mut d) = (0u32, 0i32, 0u64, 0i64);
    for _ in 0..60 {
        let (x, y) = (next(&mut seed), next(&mut seed) >> (seed & 31) | 1);
        a = a.wrapping_add(x / y) ^ (x % y);
        let (sx, sy) = (x as i32, y as i32);
        b = b.wrapping_add(sx.wrapping_div(sy)) ^ sx.wrapping_rem(sy);
        let (lx, ly) = (u64::from(x) << 32 | u64::from(y), u64::from(seed >> (x & 31)) + 1);
        c = c.wrapping_add(lx / ly) ^ (lx % ly);
        d = d.wrapping_add((lx as i64) / (ly as i64)).rotate_left(x & 63);
    }
    put(a);
    put(b as u32);
    put(c as u32);
    put((c >> 32) as u32);
    put(d as u32);
    put((d >> 32) as u32);
    // Wide products, shifts and saturation.
    let (mut p, mut q, mut s) = (1u64, 1i64, 0i32);
    for i in 0..100u32 {
        let x = next(&mut seed);
        p = p.wrapping_mul(u64::from(x) | 1).wrapping_add(u64::from(i)).rotate_right(i & 63);
        q = q.wrapping_mul(i64::from(x as i32)) ^ (q >> (i & 63));
        s = s.saturating_add(x as i32);
    }
    put(p as u32);
    put((p >> 32) as u32);
    put(q as u32);
    put((q >> 32) as u32);
    put(s as u32);
    put(sqrt(0xFFFF_FFFF_0000_0000));
    put(sqrt(p));
    // Bits.
    let mut bits = 0u32;
    for _ in 0..50 {
        let x = next(&mut seed);
        bits = bits
            .wrapping_mul(31)
            .wrapping_add(x.leading_zeros() << 10 | x.trailing_zeros() << 5 | x.count_ones())
            ^ x.swap_bytes()
            ^ x.reverse_bits();
    }
    put(bits);
    // Recursion.
    put(collatz(27));
    put((1..200).map(collatz).max().unwrap_or(0));
    // Formatting, with its tables and calls through pointers.
    let mut text = [0u8; 160];
    let mut t = Text(&mut text, 0);
    let ok = write!(t, "{} {:>9} {:#010x} {:?}", a, b, bits, Some("mV")).is_ok();
    let n = t.1;
    put(u32::from(ok) << 16 | n as u32);
    put(crc32(text[..n].iter().copied()));
    // Floating point, done in software on this core.
    let (mut f, mut g) = (1.0f32, 1.0f64);
    for i in 1..40u32 {
        f = f * 1.37 + 1.0 / i as f32;
        g = g / 1.013 + f64::from(i) * 0.25;
    }
    put(f.to_bits());
    put(g.to_bits() as u32);
    put((g.to_bits() >> 32) as u32);
    put(g as u32);
    while k < WORDS {
        out[k] = next(&mut seed);
        k += 1;
    }
}
