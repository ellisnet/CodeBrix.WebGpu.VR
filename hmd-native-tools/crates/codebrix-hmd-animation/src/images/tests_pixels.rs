//! Host tests of reading pictures from the picture-pixels form.

use crate::images::ImageSource;

/// The picture-pixels form as the .NET writer writes it.
fn picture_pixels(major: u16, minor: u16, width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = b"CBPX".to_vec();
    out.extend_from_slice(&major.to_le_bytes());
    out.extend_from_slice(&minor.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(rgba);
    out
}

#[test]
fn the_picture_pixels_form_is_read_and_checked() {
    //Arrange
    let pixels = [1, 2, 3, 4, 5, 6, 7, 8];
    let current = picture_pixels(1, 0, 2, 1, &pixels);
    let mut later_minor = picture_pixels(1, 3, 2, 1, &pixels);
    later_minor.extend_from_slice(b"more");
    //Act
    let a = ImageSource::from_picture_pixels(&current).unwrap();
    let b = ImageSource::from_picture_pixels(&later_minor).unwrap();
    let other_major = ImageSource::from_picture_pixels(&picture_pixels(2, 0, 2, 1, &pixels)).unwrap_err();
    let short = ImageSource::from_picture_pixels(&picture_pixels(1, 0, 2, 2, &pixels)).unwrap_err();
    let foreign = ImageSource::from_picture_pixels(&[0; 20]).unwrap_err();
    //Assert
    assert_eq!(a.size(), (2, 1));
    assert_eq!(a.to_rgba(), pixels.to_vec());
    assert_eq!(b.to_rgba(), pixels.to_vec());
    assert!(other_major.contains("major version 2"), "{other_major}");
    assert!(short.contains("needs 16"), "{short}");
    assert!(foreign.contains("CBPX"), "{foreign}");
}
