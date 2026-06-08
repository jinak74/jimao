use super::native_x87::{NativeF32Bits, NativeX87Error, X87Chop53, X87Ordering, X87Value};

fn channel_byte(value: X87Value) -> Result<u8, NativeX87Error> {
    let zero = X87Chop53::load_i32(0);
    let upper = X87Chop53::load_i32(255);
    let value = if X87Chop53::compare(value, zero) == X87Ordering::Less {
        zero
    } else if X87Chop53::compare(value, upper) == X87Ordering::Greater {
        upper
    } else {
        value
    };
    Ok(X87Chop53::ftol_i64(value)? as u8)
}

pub fn scale_rgb8(rgb: [u8; 3], factor: NativeF32Bits) -> Result<[u8; 3], NativeX87Error> {
    let factor = X87Chop53::load_f32(factor)?;
    let mut result = [0; 3];
    for (output, source) in result.iter_mut().zip(rgb) {
        *output = channel_byte(X87Chop53::mul(
            X87Chop53::load_i32(i32::from(source)),
            factor,
        ))?;
    }
    Ok(result)
}

pub fn interpolate_rgb8(
    source: [u8; 3],
    target: [u8; 3],
    fraction: NativeF32Bits,
) -> Result<[u8; 3], NativeX87Error> {
    let fraction = X87Chop53::load_f32(fraction)?;
    let remaining = X87Chop53::sub(X87Chop53::load_i32(1), fraction);
    let mut result = [0; 3];
    for channel in 0..3 {
        result[channel] = channel_byte(X87Chop53::add(
            X87Chop53::mul(X87Chop53::load_i32(i32::from(source[channel])), remaining),
            X87Chop53::mul(X87Chop53::load_i32(i32::from(target[channel])), fraction),
        ))?;
    }
    Ok(result)
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use serde_json::Value;

    fn rgb(value: &Value) -> [u8; 3] {
        std::array::from_fn(|i| value[i].as_u64().unwrap() as u8)
    }

    fn float(value: &Value) -> NativeF32Bits {
        NativeF32Bits::from_bits(u32::from_str_radix(value.as_str().unwrap(), 16).unwrap())
    }

}
