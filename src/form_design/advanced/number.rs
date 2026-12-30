//! Checked fixed-point decimal arithmetic. Accept decimal values only.
//! Values have up to twelve whole digits and six fractional digits.
use super::*;

const SCALE: i128 = 1_000_000;
const FORMAT: &str = "請輸入十進位數值，整數最多 12 位，小數最多 6 位";

pub(super) fn parse(input: &str) -> Result<i128> {
    let input = input.trim();
    ensure!(!input.is_empty() && input.len() <= 64, FORMAT);
    let s: String = input
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap(),
            '－' | '−' => '-',
            '＋' => '+',
            '．' => '.',
            c => c,
        })
        .collect();
    let negative = s.starts_with('-');
    let unsigned = s.strip_prefix(['-', '+']).unwrap_or(&s);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    ensure!(
        !whole.is_empty()
            && whole.len() <= 12
            && fraction.len() <= 6
            && whole
                .bytes()
                .chain(fraction.bytes())
                .all(|c| c.is_ascii_digit()),
        FORMAT
    );
    let mut n = whole.parse::<i128>()? * SCALE;
    if !fraction.is_empty() {
        n += fraction.parse::<i128>()? * 10_i128.pow(6 - fraction.len() as u32);
    }
    Ok(if negative { -n } else { n })
}

pub(super) fn validate(rule: &Rule, value: &str) -> Result<Option<i128>> {
    let bound = |s: &str| {
        if s.trim().is_empty() {
            Ok(None)
        } else {
            parse(s).map(Some)
        }
    };
    let min = bound(&rule.min).context("下限有誤")?;
    let max = bound(&rule.max).context("上限有誤")?;
    if let (Some(a), Some(b)) = (min, max) {
        ensure!(a <= b, "下限不可高於上限");
    }
    if value.trim().is_empty() {
        return Ok(None);
    }
    let n = parse(value)?;
    if let Some(a) = min {
        ensure!(n >= a, "不可低於 {}", rule.min);
    }
    if let Some(b) = max {
        ensure!(n <= b, "不可高於 {}", rule.max);
    }
    Ok(Some(n))
}

fn display(n: i128) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let units = n.abs() / SCALE;
    let fraction = n.abs() % SCALE;
    if fraction == 0 {
        return format!("{sign}{units}");
    }
    format!("{sign}{units}.{fraction:06}")
        .trim_end_matches('0')
        .to_owned()
}

pub(super) fn calculate(mode: Mode, values: &[i128]) -> Result<String> {
    ensure!((1..=MAX_INPUTS).contains(&values.len()), INVALID);
    let n = values.len() as i128;
    let value = match mode {
        Mode::Min => *values.iter().min().context(INVALID)?,
        Mode::Max => *values.iter().max().context(INVALID)?,
        Mode::Sum | Mode::Average => {
            let sum = values
                .iter()
                .try_fold(0_i128, |acc, v| acc.checked_add(*v))
                .context(INVALID)?;
            if mode == Mode::Average {
                // Round ties away from zero, without floating point drift.
                sum.checked_add(sum.signum() * (n / 2)).context(INVALID)? / n
            } else {
                sum
            }
        }
        _ => anyhow::bail!(INVALID),
    };
    ensure!(value != i128::MIN, INVALID);
    Ok(display(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_are_exact_and_never_evaluate_expressions() {
        for invalid in [
            "NaN",
            "-Inf",
            "1+1",
            "4/0",
            "=sum(A1)",
            "1e4",
            "1,000",
            "3.0000001",
            "1000000000000",
            "-",
            "+ 7",
            "1.2.3",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
        let inputs = [parse("０．１").unwrap(), parse(" 0.2 ").unwrap()];
        assert_eq!(calculate(Mode::Sum, &inputs).unwrap(), "0.3");
        assert_eq!(calculate(Mode::Average, &inputs).unwrap(), "0.15");
        assert_eq!(calculate(Mode::Average, &[-1, 0]).unwrap(), "-0.000001");
        assert_eq!(calculate(Mode::Average, &[0, 1]).unwrap(), "0.000001");
        assert_eq!(calculate(Mode::Min, &inputs).unwrap(), "0.1");
        assert_eq!(calculate(Mode::Max, &inputs).unwrap(), "0.2");
        assert!(calculate(Mode::Sum, &[]).is_err());
        assert!(calculate(Mode::Sum, &[i128::MAX, 1]).is_err());
    }

    #[test]
    fn inclusive_range_and_optional_empty() {
        let mut rule = Rule {
            mode: Mode::Number,
            min: "-1".into(),
            max: "0.25".into(),
            inputs: vec![],
        };
        for valid in ["", "0.25", "-1", "-0.50"] {
            validate(&rule, valid).unwrap();
        }
        assert!(validate(&rule, "0.250001").is_err());
        assert!(validate(&rule, "-2").is_err());
        rule.max = "-9".into();
        assert!(validate(&rule, "").is_err());
    }
}
