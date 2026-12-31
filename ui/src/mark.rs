type Segment = (i16, i16, i16, i16);

pub(super) fn design(_name: &str) -> ([u8; 3], &'static [Segment]) {
    let color = [184, 159, 255];
    let lines: &[Segment] = &[
        (14, 10, 38, 10),
        (38, 10, 50, 22),
        (50, 22, 50, 29),
        (38, 10, 38, 22),
        (38, 22, 50, 22),
        (14, 10, 14, 53),
        (14, 53, 27, 53),
        (22, 28, 31, 28),
        (22, 37, 27, 37),
        (33, 52, 36, 43),
        (36, 43, 49, 30),
        (49, 30, 55, 36),
        (55, 36, 42, 49),
        (42, 49, 33, 52),
    ];
    (color, lines)
}

pub fn pixels(name: &str) -> Vec<u8> {
    let (color, lines) = design(name);
    let mut pixels = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let (x, y) = (x as f32, y as f32);
            let outside = (x - x.clamp(14., 49.)).hypot(y - y.clamp(14., 49.)) > 14.;
            let distance = lines
                .iter()
                .map(|&(x1, y1, x2, y2)| {
                    let (a, b) = (x - x1 as f32, y - y1 as f32);
                    let (dx, dy) = ((x2 - x1) as f32, (y2 - y1) as f32);
                    let p = ((a * dx + b * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
                    (a - dx * p).hypot(b - dy * p)
                })
                .fold(64., f32::min);
            let coverage = (2.65 - distance).clamp(0., 1.);
            for (bg, fg) in [17u8, 26, 40].iter().zip(color) {
                pixels.push((*bg as f32 * (1. - coverage) + fg as f32 * coverage) as u8);
            }
            pixels.push(if outside { 0 } else { 255 });
        }
    }
    pixels
}
