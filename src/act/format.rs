pub fn net_fixed(value: f32, decimals: usize) -> String {
    if value.is_nan() {
        return "NaN".into();
    }

    if value.is_infinite() {
        return if value > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }

    let negative = value.is_sign_negative();
    let sci = format!("{:.6e}", (value as f64).abs());
    let (mantissa, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: Vec<u8> = mantissa
        .bytes()
        .filter(|byte| byte.is_ascii_digit())
        .map(|byte| byte - b'0')
        .collect();

    let point = exp + 1;
    let mut int_part: Vec<u8> = Vec::new();
    let mut frac_part: Vec<u8> = Vec::new();

    if digits.iter().all(|&digit| digit == 0) {
        int_part.push(0);
    } else {
        for (index, &digit) in digits.iter().enumerate() {
            if (index as i32) < point {
                int_part.push(digit);
            } else {
                frac_part.push(digit);
            }
        }

        for _ in digits.len() as i32..point {
            int_part.push(0);
        }

        if point < 0 {
            let mut lead = vec![0u8; (-point) as usize];
            lead.extend(frac_part);
            frac_part = lead;
        }

        if int_part.is_empty() {
            int_part.push(0);
        }
    }

    let round_up = frac_part.get(decimals).is_some_and(|&digit| digit >= 5);
    frac_part.resize(decimals, 0);

    if round_up {
        let mut carry = true;

        for digit in frac_part.iter_mut().rev() {
            if !carry {
                break;
            }

            if *digit == 9 {
                *digit = 0;
            } else {
                *digit += 1;
                carry = false;
            }
        }

        if carry {
            for digit in int_part.iter_mut().rev() {
                if !carry {
                    break;
                }

                if *digit == 9 {
                    *digit = 0;
                } else {
                    *digit += 1;
                    carry = false;
                }
            }

            if carry {
                int_part.insert(0, 1);
            }
        }
    }

    let mut out = String::new();
    let zero = int_part.iter().chain(&frac_part).all(|&digit| digit == 0);

    if negative && !zero {
        out.push('-');
    }

    for digit in int_part {
        out.push((b'0' + digit) as char);
    }

    if decimals > 0 {
        out.push('.');
        for digit in frac_part {
            out.push((b'0' + digit) as char);
        }
    }
    out
}

pub fn opt<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map(|inner| inner.to_string()).unwrap_or_default()
}

pub fn opt_fixed(value: Option<f32>, decimals: usize) -> String {
    value
        .map(|inner| net_fixed(inner, decimals))
        .unwrap_or_default()
}

pub fn hex(value: impl Into<u64>, width: usize) -> String {
    format!("{:0width$X}", value.into(), width = width)
}

#[derive(Clone, Copy, Default)]
pub struct Props {
    pub hp: Option<u32>,
    pub max_hp: Option<u32>,
    pub mp: Option<u32>,
    pub max_mp: Option<u32>,
    pub shield: Option<u8>,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub z: Option<f32>,
    pub heading: Option<f32>,
}

pub fn props_text(props: &Props) -> String {
    format!(
        "{}|{}|{}|{}|{}||{}|{}|{}|{}",
        opt(props.hp),
        opt(props.max_hp),
        opt(props.mp),
        opt(props.max_mp),
        opt(props.shield),
        opt_fixed(props.x, 2),
        opt_fixed(props.y, 2),
        opt_fixed(props.z, 2),
        opt_fixed(props.heading, 2)
    )
}

pub fn simple_uint(value: u32) -> String {
    match value {
        0 => "0".into(),
        1..=0xFF => format!("{value:02X}"),
        0x100..=0xFFFF => format!("{value:04X}"),
        0x10000..=0xFF_FFFF => format!("{value:06X}"),
        _ => format!("{value:08X}"),
    }
}

pub fn status_entries(text: &mut String, list: &[u32]) {
    let last = list.iter().rposition(|&value| value != 0).unwrap_or(0);
    for (entry_index, chunk) in list.chunks_exact(3).enumerate() {
        if entry_index * 3 > last {
            break;
        }
        for &value in chunk {
            text.push('|');
            *text += &simple_uint(value);
        }
    }
}
