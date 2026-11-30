//! The six die shapes: their corners, faces and the number on each face.
//!
//! d4 tetrahedron, d6 cube, d8 octahedron, d10 pentagonal trapezohedron, d12 dodecahedron and
//! d20 icosahedron. Opposite faces add up to `sides + 1` wherever a shape has opposite faces,
//! as on real dice.

use super::math::Vector3;

/// The golden ratio, which places the corners of the d12 and d20.
const GOLDEN_RATIO: f32 = 1.618_034;

/// One flat face of a die.
#[derive(Debug, Clone)]
pub struct DieFace {
    /// Corners in order around the face.
    pub corner_indices: Vec<usize>,
    /// Outward, length 1.
    pub normal: Vector3,
    /// Where the number sits.
    pub center: Vector3,
    /// Along the face, towards the top of its number. Length 1, at right angles to `normal`.
    pub text_up: Vector3,
    /// The number's height, in the die's own units.
    pub text_height: f32,
    pub number: u32,
}

impl DieFace {
    /// The number as printed: 6 and 9 get a dot on dice that have both, so they can't be mixed up.
    pub fn label(&self, sides: u32) -> String {
        if sides >= 9 && matches!(self.number, 6 | 9) { format!("{}.", self.number) } else { self.number.to_string() }
    }
}

#[derive(Debug, Clone)]
pub struct DieShape {
    pub sides: u32,
    pub corners: Vec<Vector3>,
    pub faces: Vec<DieFace>,
}

impl DieShape {
    /// The shape for a die of this many sides, or `None` for sizes not drawn as 3D dice.
    pub fn for_sides(sides: u32) -> Option<DieShape> {
        let (corners, faces) = match sides {
            4 => tetrahedron(),
            6 => cube(),
            8 => octahedron(),
            10 => pentagonal_trapezohedron(),
            12 => dodecahedron(),
            20 => icosahedron(),
            _ => return None,
        };
        Some(build_shape(sides, corners, faces, size_for_sides(sides)))
    }

    /// The face showing `number`.
    pub fn face_with_number(&self, number: u32) -> Option<&DieFace> {
        self.faces.iter().find(|face| face.number == number)
    }
}

/// Scales each shape so the dice look about the same size side by side.
fn size_for_sides(sides: u32) -> f32 {
    match sides {
        4 => 1.25,
        6 => 1.1,
        8 => 1.1,
        10 => 1.05,
        12 => 1.15,
        _ => 1.2,
    }
}

type CornersAndFaces = (Vec<Vector3>, Vec<Vec<usize>>);

fn tetrahedron() -> CornersAndFaces {
    let corners = vec![
        Vector3::new(1.0, 1.0, 1.0),
        Vector3::new(1.0, -1.0, -1.0),
        Vector3::new(-1.0, 1.0, -1.0),
        Vector3::new(-1.0, -1.0, 1.0),
    ];
    // Each face is opposite one corner.
    let normals: Vec<Vector3> = corners.iter().map(|&corner| -corner).collect();
    let faces = faces_facing(&corners, &normals);
    (corners, faces)
}

fn cube() -> CornersAndFaces {
    let corners = every_sign_combination(1.0, 1.0, 1.0);
    let normals = axis_directions();
    let faces = faces_facing(&corners, &normals);
    (corners, faces)
}

fn octahedron() -> CornersAndFaces {
    let corners = axis_directions();
    let normals = every_sign_combination(1.0, 1.0, 1.0);
    let faces = faces_facing(&corners, &normals);
    (corners, faces)
}

fn dodecahedron() -> CornersAndFaces {
    let corners = dodecahedron_corners();
    // Each face points at a corner of the matching icosahedron.
    let mut normals = every_sign_combination(0.0, GOLDEN_RATIO, 1.0);
    normals.extend(every_sign_combination(GOLDEN_RATIO, 1.0, 0.0));
    normals.extend(every_sign_combination(1.0, 0.0, GOLDEN_RATIO));
    let faces = faces_facing(&corners, &normals);
    (corners, faces)
}

fn icosahedron() -> CornersAndFaces {
    let corners = icosahedron_corners();
    // Each face points at a corner of the matching dodecahedron.
    let inverse = 1.0 / GOLDEN_RATIO;
    let mut normals = every_sign_combination(1.0, 1.0, 1.0);
    normals.extend(every_sign_combination(0.0, GOLDEN_RATIO, inverse));
    normals.extend(every_sign_combination(GOLDEN_RATIO, inverse, 0.0));
    normals.extend(every_sign_combination(inverse, 0.0, GOLDEN_RATIO));
    let faces = faces_facing(&corners, &normals);
    (corners, faces)
}

/// The d10: two five-sided cones of kites, the lower ring turned half a step from the upper.
fn pentagonal_trapezohedron() -> CornersAndFaces {
    let step = std::f32::consts::TAU / 5.0;
    let ring_height = 0.1;
    // The tip height that keeps every kite flat.
    let half_step_cosine = (step / 2.0).cos();
    let tip_height = ring_height * (1.0 + half_step_cosine) / (1.0 - half_step_cosine);
    let top_tip = 0;
    let bottom_tip = 1;
    let upper_ring = |index: usize| 2 + index % 5;
    let lower_ring = |index: usize| 7 + index % 5;
    let mut corners = vec![Vector3::new(0.0, 0.0, -tip_height), Vector3::new(0.0, 0.0, tip_height)];
    for index in 0..5 {
        let angle = step * index as f32;
        corners.push(Vector3::new(angle.cos(), angle.sin(), -ring_height));
    }
    for index in 0..5 {
        let angle = step * index as f32 + step / 2.0;
        corners.push(Vector3::new(angle.cos(), angle.sin(), ring_height));
    }
    let mut faces = Vec::new();
    for index in 0..5 {
        faces.push(vec![top_tip, upper_ring(index), lower_ring(index), upper_ring(index + 1)]);
        faces.push(vec![bottom_tip, lower_ring(index), upper_ring(index + 1), lower_ring(index + 1)]);
    }
    (corners, faces)
}

fn axis_directions() -> Vec<Vector3> {
    vec![
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(-1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(0.0, 0.0, -1.0),
    ]
}

/// `(±x, ±y, ±z)`, skipping repeats when a coordinate is zero.
fn every_sign_combination(x: f32, y: f32, z: f32) -> Vec<Vector3> {
    let mut points = Vec::new();
    for x_sign in [1.0, -1.0] {
        for y_sign in [1.0, -1.0] {
            for z_sign in [1.0, -1.0] {
                let point = Vector3::new(x * x_sign, y * y_sign, z * z_sign);
                if !points.contains(&point) {
                    points.push(point);
                }
            }
        }
    }
    points
}

fn icosahedron_corners() -> Vec<Vector3> {
    let mut corners = every_sign_combination(0.0, 1.0, GOLDEN_RATIO);
    corners.extend(every_sign_combination(1.0, GOLDEN_RATIO, 0.0));
    corners.extend(every_sign_combination(GOLDEN_RATIO, 0.0, 1.0));
    corners
}

fn dodecahedron_corners() -> Vec<Vector3> {
    let inverse = 1.0 / GOLDEN_RATIO;
    let mut corners = every_sign_combination(1.0, 1.0, 1.0);
    corners.extend(every_sign_combination(0.0, inverse, GOLDEN_RATIO));
    corners.extend(every_sign_combination(inverse, GOLDEN_RATIO, 0.0));
    corners.extend(every_sign_combination(GOLDEN_RATIO, 0.0, inverse));
    corners
}

/// For each direction, the face made of the corners furthest along it, in order around it.
fn faces_facing(corners: &[Vector3], directions: &[Vector3]) -> Vec<Vec<usize>> {
    directions
        .iter()
        .map(|&direction| {
            let direction = direction.normalized();
            let furthest = corners.iter().map(|corner| corner.dot(direction)).fold(f32::MIN, f32::max);
            let mut indices: Vec<usize> =
                (0..corners.len()).filter(|&index| corners[index].dot(direction) > furthest - 1e-3).collect();
            let across = direction.any_perpendicular();
            let other_across = direction.cross(across);
            let angle_of = |index: usize| corners[index].dot(other_across).atan2(corners[index].dot(across));
            indices.sort_by(|&a, &b| angle_of(a).total_cmp(&angle_of(b)));
            indices
        })
        .collect()
}

fn build_shape(sides: u32, corners: Vec<Vector3>, faces: Vec<Vec<usize>>, size: f32) -> DieShape {
    let furthest = corners.iter().map(|corner| corner.length()).fold(0.0, f32::max);
    let corners: Vec<Vector3> = corners.into_iter().map(|corner| corner * (size / furthest)).collect();
    let mut built: Vec<DieFace> =
        faces.into_iter().map(|corner_indices| describe_face(&corners, corner_indices)).collect();
    number_faces(sides, &mut built);
    DieShape { sides, corners, faces: built }
}

fn describe_face(corners: &[Vector3], corner_indices: Vec<usize>) -> DieFace {
    let points: Vec<Vector3> = corner_indices.iter().map(|&index| corners[index]).collect();
    let center = points.iter().fold(Vector3::ZERO, |sum, &point| sum + point) * (1.0 / points.len() as f32);
    // Newell's method, then turned outward.
    let mut normal = Vector3::ZERO;
    for (index, &point) in points.iter().enumerate() {
        let next = points[(index + 1) % points.len()];
        normal = normal + point.cross(next);
    }
    let mut normal = normal.normalized();
    if normal.dot(center) < 0.0 {
        normal = -normal;
    }
    // Triangles and kites read towards their first corner (a kite's first corner is its tip);
    // squares and pentagons towards the middle of their first edge.
    let towards = if points.len() == 3 || is_kite(&points) { points[0] } else { (points[0] + points[1]) * 0.5 };
    let along = towards - center;
    let text_up = (along - normal * along.dot(normal)).normalized();
    let nearest_edge = (0..points.len())
        .map(|index| distance_to_line(center, points[index], points[(index + 1) % points.len()]))
        .fold(f32::MAX, f32::min);
    DieFace { corner_indices, normal, center, text_up, text_height: nearest_edge * 1.15, number: 0 }
}

/// A four-sided face whose sides aren't all the same length.
fn is_kite(points: &[Vector3]) -> bool {
    if points.len() != 4 {
        return false;
    }
    let side = |index: usize| (points[(index + 1) % 4] - points[index]).length();
    (side(0) - side(1)).abs() > 1e-3
}

fn distance_to_line(point: Vector3, line_start: Vector3, line_end: Vector3) -> f32 {
    let along = (line_end - line_start).normalized();
    let offset = point - line_start;
    (offset - along * offset.dot(along)).length()
}

/// Numbers the faces 1..=sides, opposite faces adding up to `sides + 1` where there are any.
fn number_faces(sides: u32, faces: &mut [DieFace]) {
    let mut next_low = 1;
    for index in 0..faces.len() {
        if faces[index].number != 0 {
            continue;
        }
        let normal = faces[index].normal;
        let opposite = (0..faces.len())
            .find(|&other| other != index && faces[other].number == 0 && faces[other].normal.dot(normal) < -0.999);
        faces[index].number = next_low;
        if let Some(opposite) = opposite {
            faces[opposite].number = sides + 1 - next_low;
        }
        next_low += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_has_one_flat_outward_face_per_number() {
        for sides in [4, 6, 8, 10, 12, 20] {
            let shape = DieShape::for_sides(sides).expect("a shape");
            assert_eq!(shape.faces.len(), sides as usize, "d{sides} faces");
            let mut numbers: Vec<u32> = shape.faces.iter().map(|face| face.number).collect();
            numbers.sort_unstable();
            assert_eq!(numbers, (1..=sides).collect::<Vec<_>>(), "d{sides} numbers");
            for face in &shape.faces {
                assert!(face.normal.dot(face.center) > 0.0, "d{sides} face {} points inward", face.number);
                assert!(face.text_up.dot(face.normal).abs() < 1e-4, "d{sides} text lies on the face");
                assert!(face.text_height > 0.05, "d{sides} face {} has room for its number", face.number);
                let plane = face.center.dot(face.normal);
                for &corner in &face.corner_indices {
                    let off_plane = (shape.corners[corner].dot(face.normal) - plane).abs();
                    assert!(off_plane < 1e-3, "d{sides} face {} isn't flat", face.number);
                }
            }
        }
    }

    #[test]
    fn opposite_faces_add_up_to_one_more_than_the_sides() {
        for sides in [6, 8, 10, 12, 20] {
            let shape = DieShape::for_sides(sides).expect("a shape");
            for face in &shape.faces {
                let opposite =
                    shape.faces.iter().find(|other| other.normal.dot(face.normal) < -0.999).expect("an opposite face");
                assert_eq!(face.number + opposite.number, sides + 1, "d{sides}");
            }
        }
    }

    #[test]
    fn other_sizes_have_no_shape() {
        assert!(DieShape::for_sides(100).is_none());
        assert!(DieShape::for_sides(7).is_none());
    }
}
