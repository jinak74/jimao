use super::native_x87::{NativeF64Bits, X87Chop53 as X, X87Ordering, X87Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BallisticGravity {
    Rules(i32),
    Value(NativeF64Bits),
}

fn ballistic_gravity(gravity: BallisticGravity, floater: bool) -> X87Value {
    let mut gravity = match gravity {
        BallisticGravity::Rules(value) => X::load_i32(value),
        BallisticGravity::Value(bits) => {
            X::load_f64(bits).expect("the Phobos Gravity= reader drops a non-finite value")
        }
    };
    if floater {
        gravity = X::mul(gravity, X::load_f64(NativeF64Bits::HALF).unwrap());
    }
    X::load_f64(X::store_f64(gravity).unwrap()).unwrap()
}

pub(crate) fn ballistic_launch_speed(
    distance: i32,
    gravity: BallisticGravity,
    floater: bool,
) -> i32 {
    let gravity = ballistic_gravity(gravity, floater);
    let product = X::mul(
        X::mul(X::load_i32(distance), gravity),
        X::load_f64(NativeF64Bits::from_bits(0x3ff3_3333_3333_3333)).unwrap(),
    );
    let stored = X::load_f64(X::store_f64(product).unwrap()).unwrap();
    let root = super::native_x87::sqrt_approx_f32(stored)
        .expect("signed32 ballistic inputs fit the native square-root lookup domain");
    X::ftol_i64(X::load_f32(root).unwrap())
        .expect("ballistic speed fits the native signed64 conversion") as i32
}

pub(crate) fn ballistic_can_reach(
    speed: i32,
    distance: i32,
    height: i32,
    gravity: BallisticGravity,
    floater: bool,
) -> bool {
    let gravity = ballistic_gravity(gravity, floater);
    let constant = |bits: NativeF64Bits| X::load_f64(bits).unwrap();
    let zero = constant(NativeF64Bits::POSITIVE_ZERO);
    let double = |value: X87Value| {
        X::load_f64(X::store_f64(value).expect("signed32 ballistics stay finite")).unwrap()
    };
    let v = X::load_i32(speed);
    let mut d = X::load_i32(distance);
    if X::compare(d, zero) == X87Ordering::Equal {
        d = constant(NativeF64Bits::from_bits(0x3f50_624d_d2f1_a9fc));
    }
    let h = double(X::load_i32(height));
    let v2 = double(X::mul(v, v));
    let d2 = double(X::mul(d, d));
    let v4 = X::mul(v, X::mul(v2, v));
    let lift = X::mul(X::mul(v2, h), gravity);
    let disc = X::sub(
        X::sub(v4, X::add(lift, lift)),
        X::mul(X::mul(gravity, gravity), d2),
    );
    if X::compare(disc, zero) == X87Ordering::Less {
        return false;
    }
    let disc = double(disc);
    let den = X::add(
        X::div(X::mul(h, h), d2).expect("d² is never zero"),
        constant(NativeF64Bits::ONE),
    );
    let den = X::add(den, den);
    if X::compare(den, zero) == X87Ordering::Equal {
        return false;
    }
    let den = double(den);
    let base = double(X::sub(v2, X::mul(h, gravity)));
    let root = X::load_f32(
        super::native_x87::sqrt_approx_f32(disc).expect("a finite discriminant has a root"),
    )
    .expect("Sqrt_Approx returns a finite value");
    let near = X::div(X::add(root, base), den).expect("the denominator is not zero");
    if X::compare(near, zero) != X87Ordering::Less {
        return true;
    }
    let far = X::div(X::sub(base, root), den).expect("the denominator is not zero");
    X::compare(far, zero) != X87Ordering::Less
}
