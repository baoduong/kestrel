#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Length,
    Mass,
    Temperature,
    Data,
    Duration,
}

// (family, size of one unit in the base unit, reading at the base origin).
// The temperature origin is freezing water; all other families share zero.
fn unit(name: &str) -> Option<(Family, f64, f64)> {
    use Family::{Data, Duration, Length, Mass, Temperature};

    Some(match name {
        "mm" | "millimeter" | "millimeters" => (Length, 0.001, 0.0),
        "cm" | "centimeter" | "centimeters" => (Length, 0.01, 0.0),
        "m" | "meter" | "meters" => (Length, 1.0, 0.0),
        "km" | "kilometer" | "kilometers" => (Length, 1000.0, 0.0),
        "in" | "inch" | "inches" => (Length, 0.0254, 0.0),
        "ft" | "foot" | "feet" => (Length, 0.3048, 0.0),
        "yd" | "yard" | "yards" => (Length, 0.9144, 0.0),
        "mi" | "mile" | "miles" => (Length, 1609.344, 0.0),
        "mg" | "milligram" | "milligrams" => (Mass, 0.001, 0.0),
        "g" | "gram" | "grams" => (Mass, 1.0, 0.0),
        "kg" | "kilogram" | "kilograms" => (Mass, 1000.0, 0.0),
        "oz" | "ounce" | "ounces" => (Mass, 28.349_523_125, 0.0),
        "lb" | "lbs" | "pound" | "pounds" => (Mass, 453.592_37, 0.0),
        "c" | "C" | "°C" | "Celsius" | "celsius" => (Temperature, 1.0, 0.0),
        "f" | "F" | "°F" | "Fahrenheit" | "fahrenheit" => (Temperature, 5.0 / 9.0, 32.0),
        "k" | "K" | "kelvin" | "Kelvin" => (Temperature, 1.0, 273.15),
        "B" | "byte" | "bytes" => (Data, 1.0, 0.0),
        "kB" | "KB" => (Data, 1e3, 0.0),
        "MB" => (Data, 1e6, 0.0),
        "GB" => (Data, 1e9, 0.0),
        "TB" => (Data, 1e12, 0.0),
        "KiB" => (Data, 1024.0, 0.0),
        "MiB" => (Data, 1_048_576.0, 0.0),
        "GiB" => (Data, 1_073_741_824.0, 0.0),
        "ms" | "millisecond" | "milliseconds" => (Duration, 0.001, 0.0),
        "s" | "sec" | "second" | "seconds" => (Duration, 1.0, 0.0),
        "min" | "minute" | "minutes" => (Duration, 60.0, 0.0),
        "h" | "hr" | "hour" | "hours" => (Duration, 3600.0, 0.0),
        "d" | "day" | "days" => (Duration, 86_400.0, 0.0),
        _ => return None,
    })
}

pub(crate) fn convert(value: f64, suffix: &str) -> Option<(f64, &str)> {
    let mut words = suffix.split_whitespace();
    let (from, scale, origin) = unit(words.next()?)?;
    if !matches!(words.next()?, "in" | "to") {
        return None;
    }
    let target = words.next()?;
    let (to, target_scale, target_origin) = unit(target)?;
    if from != to || words.next().is_some() {
        return None;
    }
    let value = if scale.to_bits() == target_scale.to_bits() {
        value + (target_origin - origin)
    } else {
        (value - origin).mul_add(scale / target_scale, target_origin)
    };
    Some((value, target))
}
