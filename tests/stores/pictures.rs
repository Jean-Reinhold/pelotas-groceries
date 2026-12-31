//! A flat drawing of each product, for the page and for a demo.

/// Finds the drawing for "/250x250/milk.svg" or for "/milk-7890100000016.svg".
pub fn find(path: &str) -> Option<String> {
    let file = path.rsplit('/').next()?.strip_suffix(".svg")?;
    let shapes = match file.split('-').next()? {
        "milk" => {
            "<path fill='#1f5fa8' d='M37 8h26v9H37z'/><path fill='#3f86d6' d='M37 17h26l10 17H27z'/>\
             <path fill='#e6eff9' d='M27 34h46v58H27z'/><path fill='#cddff2' d='M61 34h12v58H61z'/>\
             <path fill='#3f86d6' d='M27 68q11.500-11 23 0t23 0v24H27z'/>"
        }
        "rice" => {
            "<path fill='#efe3c8' d='M25 10h50l-4 9q9 34 6 70-27 7-54 0-3-36 6-70z'/>\
             <path fill='#c8372d' d='M24.500 38h51q2.500 15 2.300 30H22.200q0-15 2.300-30z'/>\
             <g fill='#fff'><ellipse cx='39' cy='50' rx='7' ry='2.800' transform='rotate(-35 39 50)'/>\
             <ellipse cx='53' cy='58' rx='7' ry='2.800' transform='rotate(20 53 58)'/>\
             <ellipse cx='63' cy='47' rx='7' ry='2.800' transform='rotate(-15 63 47)'/>\
             <ellipse cx='38' cy='61' rx='7' ry='2.800' transform='rotate(10 38 61)'/></g>"
        }
        "coffee" => {
            "<path fill='#6b4028' d='M32 8h36l6 12H26z'/><path fill='#4a2a18' d='M26 20h48v72H26z'/>\
             <path fill='#e9c46a' d='M26 38h48v36H26z'/>\
             <g transform='rotate(28 50 56)'><ellipse cx='50' cy='56' rx='9.500' ry='13' fill='#4a2a18'/>\
             <path fill='none' stroke='#e9c46a' stroke-width='2.500' d='M50 43q-5 6.500 0 13t0 13'/></g>"
        }
        "beans" => {
            "<path fill='#dfe7d3' d='M25 10h50l-4 9q9 34 6 70-27 7-54 0-3-36 6-70z'/>\
             <path fill='#3a7d44' d='M29 19h42l3 15H26z'/>\
             <g fill='#2a2230'><ellipse cx='38' cy='52' rx='8' ry='5' transform='rotate(-25 38 52)'/>\
             <ellipse cx='56' cy='49' rx='8' ry='5' transform='rotate(18 56 49)'/>\
             <ellipse cx='47' cy='63' rx='8' ry='5' transform='rotate(-8 47 63)'/>\
             <ellipse cx='65' cy='62' rx='8' ry='5' transform='rotate(-40 65 62)'/>\
             <ellipse cx='35' cy='74' rx='8' ry='5' transform='rotate(24 35 74)'/>\
             <ellipse cx='56' cy='77' rx='8' ry='5' transform='rotate(5 56 77)'/></g>"
        }
        "paper" => {
            "<g id='roll'><path fill='#d3dbe4' d='M8 58v24q0 8 20 8t20-8V58z'/>\
             <ellipse cx='28' cy='58' rx='20' ry='8' fill='#eef2f6'/><ellipse cx='28' cy='58' rx='7' ry='2.800' fill='#b99470'/></g>\
             <use href='#roll' x='44'/><use href='#roll' x='22' y='-40'/>"
        }
        "bananas" => {
            "<path fill='#d9a514' d='M27 20q-14 40 12 62 8 6 13 1Q34 58 38 19z'/>\
             <path fill='#f2c022' d='M32 20q-4 40 26 58 9 5 13-1Q46 58 43 19z'/>\
             <path fill='#ffd83d' d='M37 20q4 38 40 48 10 2 12-5Q56 52 48 18z'/>\
             <path fill='#6b4a1f' d='M28 9h15l6 12H26z'/>"
        }
        "water" => {
            "<path fill='#23877b' d='M42 6h16v10H42z'/>\
             <path fill='#b9e3f4' d='M43 16h14v8q11 7 11 18v44q0 7-7 7H39q-7 0-7-7V42q0-11 11-18z'/>\
             <path fill='#1f7fb5' d='M32 46h36v22H32z'/>\
             <g fill='#fff'><circle cx='42' cy='80' r='2.500'/><circle cx='52' cy='75' r='2'/><circle cx='58' cy='83' r='3'/>\
             <circle cx='45' cy='36' r='2'/><circle cx='55' cy='32' r='2.500'/><path d='M50 50q-7 9 0 13 7-4 0-13z'/></g>"
        }
        "candy" => {
            "<path fill='#f39abb' d='M32 50 8 32q6 18 0 36zM68 50l24-18q-6 18 0 36z'/>\
             <circle cx='50' cy='50' r='25' fill='#e5447b'/>\
             <path fill='none' stroke='#fff' stroke-width='5' stroke-linecap='round' d='M37 36q9 14 0 28M50 30q12 20 0 40M63 36q9 14 0 28'/>"
        }
        _ => return None,
    };
    Some(format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'>{shapes}</svg>"
    ))
}
