#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

fn read_array<const N: usize>(data: &[u8], offset: usize) -> Option<[u8; N]> {
    data.get(offset..)?.first_chunk::<N>().copied()
}

pub fn array_at<const AT: usize, const N: usize, const L: usize>(bytes: &[u8; L]) -> [u8; N] {
    const { assert!(AT + N <= L, "a fixed field past the end of its buffer") };
    std::array::from_fn(|index| bytes[AT + index])
}

pub fn read_u16_le(data: &[u8], offset: usize) -> Option<u16> {
    read_array(data, offset).map(u16::from_le_bytes)
}

pub fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    read_array(data, offset).map(u32::from_le_bytes)
}

pub fn read_i32_le(data: &[u8], offset: usize) -> Option<i32> {
    read_array(data, offset).map(i32::from_le_bytes)
}

pub fn read_f32_le(data: &[u8], offset: usize) -> Option<f32> {
    read_array(data, offset).map(f32::from_le_bytes)
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn test_read_u16_le() {

        let data: &[u8] = &[0x01, 0x02, 0xFF];
        assert_eq!(read_u16_le(data, 0), Some(0x0201));
        assert_eq!(read_u16_le(data, 2), None);
        assert_eq!(read_u16_le(data, usize::MAX), None);
    }

    #[test]
    fn test_read_i32_le_negative() {

        let data: &[u8] = &[0xFF, 0xFF, 0xFF, 0xFF];
        assert_eq!(read_i32_le(data, 0), Some(-1));
        assert_eq!(read_i32_le(data, 1), None);
    }

    #[test]
    fn test_read_f32_le() {

        let data: &[u8] = &[0x00, 0x00, 0x80, 0x3F];
        let val: f32 = read_f32_le(data, 0).unwrap();
        assert!((val - 1.0).abs() < f32::EPSILON);
    }
}
