use super::*;

/// Точка фото на вирівняному обличчі.
fn placed(placement: Placement, [x, y]: [f32; 2]) -> [f32; 2] {
    let Placement { a, b, .. } = placement;
    [
        a * x - b * y + placement.shift_x,
        b * x + a * y + placement.shift_y,
    ]
}

fn assert_near(points: [f32; 2], expected: [f32; 2]) {
    for (value, expected) in points.into_iter().zip(expected) {
        assert!((value - expected).abs() < 0.005, "{points:?} {expected:?}");
    }
}

#[test]
fn template_points_map_to_themselves() {
    let placement = Placement::of(&TEMPLATE);
    for point in TEMPLATE {
        assert_near(placed(placement, point), point);
    }
}

#[test]
fn rotated_and_scaled_points_are_brought_back_to_the_template() {
    // Обличчя втричі більше, повернуте на 30° і зсунуте.
    let (sin, cos) = std::f32::consts::FRAC_PI_6.sin_cos();
    let on_photo = TEMPLATE.map(|[x, y]| {
        let (x, y) = (x * 3.0, y * 3.0);
        [x * cos - y * sin + 500.0, x * sin + y * cos + 200.0]
    });
    let placement = Placement::of(&on_photo);
    for (point, expected) in on_photo.into_iter().zip(TEMPLATE) {
        assert_near(placed(placement, point), expected);
    }
}
