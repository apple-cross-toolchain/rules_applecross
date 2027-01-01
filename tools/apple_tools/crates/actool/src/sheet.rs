//! The sheet the images of a group's layers with several shapes and a fill of their own lie on in Xcode's renderer. Their edges are
//! smoothed over 2x2 blocks of its texels, so where a layer's blocks start hangs on where its image lands, and with that on the
//! others'. Found by drawing sheets of plain boxes of our own and reading where the blocks start (docs/clean-room/icon-renderer.md).

/// A sheet's width and height. Its columns are half as wide.
pub const SHEET: i32 = 1024;
/// The room left after each image, to the right and below.
const GAP: i32 = 2;

/// Where images of these sizes (width, height) land, in the order their layers are listed: the sheet each is on and its corner there.
///
/// Images wider than a column come first, one under another in their layers' order. The others follow, the highest first and one as high as
/// another in their layers' order: one row all across under the wide ones, or on a new sheet if its first image has no room there, and
/// then rows a column wide, each where that column ends higher, on the left if neither does. What doesn't fit starts a new sheet, and no
/// image goes back to one before. None for one too large for a sheet with the room beside it: it is an image of its own.
pub fn places(sizes: &[(i32, i32)]) -> Vec<Option<(usize, i32, i32)>> {
    places_on(SHEET, sizes, false)
}

/// `places` on sheets as wide and high as `side`, the last image listed after all others where `last` says so.
pub fn places_on(side: i32, sizes: &[(i32, i32)], last: bool) -> Vec<Option<(usize, i32, i32)>> {
    let column = side / 2;
    let mut out = vec![None; sizes.len()];
    let room = |i: usize| (sizes[i].0 + GAP, sizes[i].1 + GAP);
    let shared = (0..sizes.len()).filter(|&i| room(i).0 <= side && room(i).1 <= side);
    let (wide, mut narrow): (Vec<usize>, Vec<usize>) = shared.partition(|&i| room(i).0 > column);
    narrow.sort_by_key(|&i| (last && i + 1 == sizes.len(), -sizes[i].1));
    // the sheet, how far down its two columns are used, and the row that takes more: where it starts, how far it is used and where it ends
    let (mut sheet, mut used) = (0, [0; 2]);
    for i in wide {
        let h = room(i).1;
        if used[0] + h > side {
            (sheet, used) = (sheet + 1, [0; 2]);
        }
        out[i] = Some((sheet, 0, used[0]));
        used = [used[0] + h; 2];
    }
    if narrow.first().is_some_and(|&i| used[0] + room(i).1 > side) {
        (sheet, used) = (sheet + 1, [0; 2]);
    }
    let mut row = (0, used[0], side);
    for i in narrow {
        let (w, h) = room(i);
        let (x, top, end) = match row {
            r if r.0 + w <= r.2 => r,
            _ => {
                let mut c = usize::from(used[1] < used[0]);
                if used[c] + h > side {
                    (sheet, used, c) = (sheet + 1, [0; 2], 0);
                }
                let left = c as i32 * column;
                (left, used[c], left + column)
            }
        };
        out[i] = Some((sheet, x, top));
        for c in [0, 1] {
            if x < (c + 1) * column && x + w > c * column {
                used[c as usize] = used[c as usize].max(top + h);
            }
        }
        row = (x + w, top, end);
    }
    out
}

/// The whole pixels (x0, y0, x1, y1) an image with these bounds takes: its far sides are cut down to 1024ths first: 739.00007 ends at 739, 101.00137 at 102.
/// Where between those two it changes isn't measured.
pub fn taken(b: (f64, f64, f64, f64)) -> (i32, i32, i32, i32) {
    let up = |v: f64| ((v * 1024.0).floor() / 1024.0).ceil() as i32;
    (b.0.floor() as i32, b.1.floor() as i32, up(b.2), up(b.3))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows, columns and sheets as Xcode's: every layer of 12 sheets of ours with 64 shapes each and of 30 with plain boxes starts its blocks there.
    #[test]
    fn images_land_as_on_xcodes_sheet() {
        // 64 of 85x85: 11 across, then five to a column
        let all = places(&[(85, 85); 64]);
        assert_eq!([10, 11, 15, 16, 21].map(|i| all[i].unwrap()), [(0, 870, 0), (0, 0, 87), (0, 348, 87), (0, 512, 87), (0, 0, 174)]);
        // a column starts under the highest images over it, the higher ones on the left here
        let mixed: Vec<_> = (0..14).map(|i| (100, if i < 4 { 90 } else { 80 })).collect();
        let mixed = places(&mixed);
        assert_eq!([9, 10, 13].map(|i| mixed[i].unwrap()), [(0, 918, 0), (0, 512, 82), (0, 818, 82)]);
        // sheets after the first have no row across: 1,013 high ones leave no room under them
        let tall = places(&[(262, 924), (225, 901), (177, 856), (227, 1013), (143, 1013), (221, 989), (191, 980)]);
        assert_eq!(tall.iter().flatten().copied().collect::<Vec<_>>(), [(1, 0, 0), (1, 264, 0), (1, 512, 0), (0, 0, 0), (0, 229, 0), (0, 374, 0), (0, 597, 0)]);
        // wide ones in their layers' order, whatever their height; one as wide as the sheet isn't on it
        let wide = [(704, 194), (997, 138), (841, 194), (940, 133), (784, 109), (910, 131), (836, 133), (797, 113), (891, 223), (808, 144), (1024, 128), (876, 286), (891, 287), (787, 242), (873, 243), (732, 263)];
        let odd: Vec<_> = places(&wide).iter().map(|p| p.map(|p| p.2 % 2)).collect();
        assert_eq!(odd, [0, 0, 0, 0, 1, 0, 0, 1, 0, 1, 2, 1, 0, 1, 1, 0].map(|v| (v < 2).then_some(v)));
        // wide ones among others: all of them first, then the row across, under them or on a new sheet where it has no room there; 1,022 pixels fit
        // on a sheet, 1,023 don't. For each image whether it lies on an odd column (1) and an odd row (2), as read off Xcode's
        let odd = |sizes: &[(i32, i32)]| places(sizes).iter().map(|p| p.map_or("-".into(), |(_, x, y)| (x % 2 + 2 * (y % 2)).to_string())).collect::<String>();
        let under = [(91, 82), (95, 88), (97, 76), (92, 75), (72, 89), (74, 79), (72, 77), (777, 163), (93, 75), (86, 83), (89, 88), (73, 76), (91, 86), (93, 88), (79, 82), (90, 80), (74, 86), (71, 80), (85, 79), (84, 88), (89, 76), (89, 91), (560, 64), (76, 91), (98, 80), (70, 91), (82, 77), (77, 90), (94, 76), (82, 76), (95, 81), (98, 84), (91, 76), (76, 90), (88, 85), (86, 82)];
        assert_eq!(odd(&under), "221020100230323121030223031311021220");
        let after = [(99, 75), (72, 79), (1021, 57), (88, 90), (94, 80), (85, 83), (1022, 63), (82, 81), (92, 75), (93, 79), (1023, 71), (91, 78), (99, 81), (90, 1022), (93, 80), (81, 1023), (80, 83), (80, 79), (90, 88), (94, 87), (72, 86)];
        assert_eq!(odd(&after), "2200002102-3100-13000");
    }

    /// On the iPhone the coverage of a group's layers lies on sheets of 1280: two of our sheets, each layer's odd column (1) and odd row (2) as read off
    /// Xcode's image, `.` where its pixels don't say. In the second a lowest layer of 49x49 comes last.
    #[test]
    fn coverage_lands_as_on_the_iphones_sheet() {
        let odd = |side: i32, sizes: &[(i32, i32)], last: bool, read: &str| {
            let places = places_on(side, sizes, last);
            read.chars().zip(places).filter(|(c, p)| *c != '.' && p.map(|p| (p.1 % 2 + 2 * (p.2 % 2)).to_string()) != Some(c.to_string())).count()
        };
        let first = [(117, 68), (100, 65), (107, 79), (39, 105), (31, 31), (58, 27), (76, 76), (45, 44), (33, 33), (46, 46), (68, 67), (96, 89), (101, 116), (118, 64), (47, 69), (67, 118), (47, 73), (119, 116), (32, 53), (29, 105), (84, 90), (40, 40), (42, 25), (47, 105), (78, 70), (77, 77), (27, 33), (42, 111), (45, 44), (56, 97), (877, 895)];
        let read = "20.3022000.2..3...02.0..3.1..2.";
        assert_eq!([odd(1280, &first, false, read), odd(SHEET, &first, false, read)], [0, 4]);
        let second = [(45, 65), (38, 32), (74, 51), (69, 37), (95, 51), (44, 57), (752, 652), (31, 52), (29, 53), (36, 37), (625, 480), (39, 40), (29, 50), (97, 34), (66, 100), (195, 636), (75, 51), (49, 49)];
        let read = ".....1...0.01000..";
        assert_eq!([odd(1280, &second, true, read), odd(1280, &second, false, read), odd(SHEET, &second, true, read)], [0, 3, 6]);
    }

    #[test]
    fn far_sides_are_cut_to_1024ths() {
        assert_eq!(taken((143.999978, 17.000005, 739.00007, 867.005)), (143, 17, 739, 868));
        assert_eq!(taken((0.5, 1.0, 2.004, 3.0)), (0, 1, 3, 3));
        assert_eq!(taken((94.0, 43.0, 101.00136, 50.0)), (94, 43, 102, 50));
    }
}
