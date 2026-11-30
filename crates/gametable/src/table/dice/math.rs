//! The little 3D maths the dice need: vectors and rotation quaternions.
//!
//! Axes follow the screen: x to the right, y down, z into the screen, so the viewer looks along
//! +z and a face is towards them when its normal has a negative z.

use std::ops::{Add, Mul, Neg, Sub};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vector3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vector3 {
    pub const ZERO: Vector3 = Vector3::new(0.0, 0.0, 0.0);
    /// Straight at the viewer.
    pub const TOWARDS_VIEWER: Vector3 = Vector3::new(0.0, 0.0, -1.0);
    /// Up on the screen.
    pub const SCREEN_UP: Vector3 = Vector3::new(0.0, -1.0, 0.0);

    pub const fn new(x: f32, y: f32, z: f32) -> Vector3 {
        Vector3 { x, y, z }
    }

    pub fn dot(self, other: Vector3) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Vector3) -> Vector3 {
        Vector3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// This direction with length 1 (zero stays zero).
    pub fn normalized(self) -> Vector3 {
        let length = self.length();
        if length <= f32::EPSILON { self } else { self * (1.0 / length) }
    }

    /// Any direction at right angles to this one.
    pub fn any_perpendicular(self) -> Vector3 {
        let helper = if self.x.abs() < 0.9 { Vector3::new(1.0, 0.0, 0.0) } else { Vector3::new(0.0, 1.0, 0.0) };
        self.cross(helper).normalized()
    }
}

impl Add for Vector3 {
    type Output = Vector3;
    fn add(self, other: Vector3) -> Vector3 {
        Vector3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Vector3 {
    type Output = Vector3;
    fn sub(self, other: Vector3) -> Vector3 {
        Vector3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f32> for Vector3 {
    type Output = Vector3;
    fn mul(self, factor: f32) -> Vector3 {
        Vector3::new(self.x * factor, self.y * factor, self.z * factor)
    }
}

impl Neg for Vector3 {
    type Output = Vector3;
    fn neg(self) -> Vector3 {
        Vector3::new(-self.x, -self.y, -self.z)
    }
}

/// A rotation, as a unit quaternion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rotation {
    w: f32,
    x: f32,
    y: f32,
    z: f32,
}

impl Rotation {
    pub const IDENTITY: Rotation = Rotation { w: 1.0, x: 0.0, y: 0.0, z: 0.0 };

    /// Turning `angle` radians about `axis`.
    pub fn about_axis(axis: Vector3, angle: f32) -> Rotation {
        let axis = axis.normalized();
        let (sine, cosine) = (angle / 2.0).sin_cos();
        Rotation { w: cosine, x: axis.x * sine, y: axis.y * sine, z: axis.z * sine }
    }

    /// The shortest rotation that turns direction `from` onto direction `to`.
    pub fn between(from: Vector3, to: Vector3) -> Rotation {
        let (from, to) = (from.normalized(), to.normalized());
        let cosine = from.dot(to);
        if cosine < -0.9999 {
            return Rotation::about_axis(from.any_perpendicular(), std::f32::consts::PI);
        }
        let axis = from.cross(to);
        Rotation { w: 1.0 + cosine, x: axis.x, y: axis.y, z: axis.z }.normalized()
    }

    /// `self` applied after `first`.
    pub fn after(self, first: Rotation) -> Rotation {
        let (a, b) = (self, first);
        Rotation {
            w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
            x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
            y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
            z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
        }
        .normalized()
    }

    pub fn rotate(self, vector: Vector3) -> Vector3 {
        let axis = Vector3::new(self.x, self.y, self.z);
        let twice_cross = axis.cross(vector) * 2.0;
        vector + twice_cross * self.w + axis.cross(twice_cross)
    }

    /// Part way from `self` (at 0) to `target` (at 1) along the shortest arc.
    pub fn towards(self, target: Rotation, fraction: f32) -> Rotation {
        let mut target = target;
        let mut cosine = self.w * target.w + self.x * target.x + self.y * target.y + self.z * target.z;
        if cosine < 0.0 {
            target = Rotation { w: -target.w, x: -target.x, y: -target.y, z: -target.z };
            cosine = -cosine;
        }
        let (from_weight, to_weight) = if cosine > 0.9995 {
            (1.0 - fraction, fraction)
        } else {
            let angle = cosine.acos();
            let sine = angle.sin();
            (((1.0 - fraction) * angle).sin() / sine, (fraction * angle).sin() / sine)
        };
        Rotation {
            w: self.w * from_weight + target.w * to_weight,
            x: self.x * from_weight + target.x * to_weight,
            y: self.y * from_weight + target.y * to_weight,
            z: self.z * from_weight + target.z * to_weight,
        }
        .normalized()
    }

    fn normalized(self) -> Rotation {
        let length = (self.w * self.w + self.x * self.x + self.y * self.y + self.z * self.z).sqrt();
        if length <= f32::EPSILON {
            return Rotation::IDENTITY;
        }
        Rotation { w: self.w / length, x: self.x / length, y: self.y / length, z: self.z / length }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vector3, b: Vector3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn between_turns_one_direction_onto_another() {
        let pairs = [
            (Vector3::new(1.0, 0.0, 0.0), Vector3::TOWARDS_VIEWER),
            (Vector3::new(0.3, -0.8, 0.5), Vector3::new(-0.1, 0.2, 0.9)),
            (Vector3::TOWARDS_VIEWER, -Vector3::TOWARDS_VIEWER),
        ];
        for (from, to) in pairs {
            assert!(
                close(Rotation::between(from, to).rotate(from.normalized()), to.normalized()),
                "{from:?} -> {to:?}"
            );
        }
    }

    #[test]
    fn rotations_compose_and_blend() {
        let quarter_turn = Rotation::about_axis(Vector3::new(0.0, 0.0, 1.0), std::f32::consts::FRAC_PI_2);
        let half_turn = quarter_turn.after(quarter_turn);
        assert!(close(half_turn.rotate(Vector3::new(1.0, 0.0, 0.0)), Vector3::new(-1.0, 0.0, 0.0)));
        assert!(close(
            Rotation::IDENTITY.towards(half_turn, 0.5).rotate(Vector3::new(1.0, 0.0, 0.0)),
            Vector3::new(0.0, 1.0, 0.0)
        ));
        assert_eq!(Rotation::IDENTITY.towards(half_turn, 1.0).rotate(Vector3::new(0.0, 0.0, 1.0)).z.round(), 1.0);
    }
}
