use spellbar_calc::{AnswerKind, Calculator, Settings};

use crate::{calc, check_display, check_explanation, check_kind, check_none, check_raw};

#[test]
fn length_mass_volume_area() {
    check_display(
        &calc(),
        &[
            ("5 km to mi", "3.10686 mi"),
            ("5km in miles", "3.10686 mi"),
            ("5 kilometres to miles", "3.10686 mi"),
            ("5 kilometers to miles", "3.10686 mi"),
            ("1 mile in km", "1.60934 km"),
            ("3 ft 4 in to cm", "101.6 cm"),
            ("3 feet and 4 inches to cm", "101.6 cm"),
            ("5'10\" to cm", "177.8 cm"),
            ("180 cm to ft in", "5 ft 10.8661 in"),
            ("6 ft to ft in", "6 ft 0 in"),
            ("10 in cm", "25.4 cm"),
            ("12 in to ft", "1 ft"),
            ("1 light year to km", "9,460,730,000,000 km"),
            ("1 light year to m", "9.46073e15 m"),
            ("1 nautical mile to m", "1,852 m"),
            ("1 kg to lb", "2.20462 lb"),
            ("10 lbs in kg", "4.53592 kg"),
            ("16 oz to g", "453.592 g"),
            ("1 stone to kg", "6.35029 kg"),
            ("1 gallon to liters", "3.78541 L"),
            ("500 ml to cups", "2.11338 cup"),
            ("2 tbsp to tsp", "6 tsp"),
            ("1 fl oz to ml", "29.5735 mL"),
            ("1 acre in m2", "4,046.86 m²"),
            ("1 hectare to acres", "2.47105 ac"),
            ("10 square feet to m²", "0.92903 m²"),
            ("1 sq mi to km2", "2.58999 km²"),
            ("1 m^3 to L", "1,000 L"),
            ("1 cubic foot in liters", "28.3168 L"),
        ],
    );
}

#[test]
fn temperature() {
    check_display(
        &calc(),
        &[
            ("100 f to c", "37.7778 °C"),
            ("100 °C to °F", "212 °F"),
            ("100°C in fahrenheit", "212 °F"),
            ("0 c in k", "273.15 K"),
            ("-40 c to f", "-40 °F"),
            ("300 K to C", "26.85 °C"),
            ("98.6 fahrenheit to celsius", "37 °C"),
            ("20 degrees celsius to fahrenheit", "68 °F"),
        ],
    );
}

#[test]
fn data() {
    check_display(
        &calc(),
        &[
            ("1.5 GiB in MB", "1,610.61 MB"),
            ("1 GB to MiB", "953.674 MiB"),
            ("1 KB to bytes", "1,000 B"),
            ("1 kb to bytes", "1,000 B"),
            ("1 KiB in bytes", "1,024 B"),
            ("8 bits to bytes", "1 B"),
            ("1 byte to bits", "8 bit"),
            ("1 Mb to kB", "125 kB"),
            ("100 Mbps to MB/s", "12.5 MB/s"),
            ("1 TB to GiB", "931.323 GiB"),
            ("2 megabytes to kilobytes", "2,000 kB"),
        ],
    );
}

#[test]
fn speed_energy_power_pressure_angle_frequency() {
    check_display(
        &calc(),
        &[
            ("60 mph in km/h", "96.5606 km/h"),
            ("100 km/h to mph", "62.1371 mph"),
            ("100 kph to mph", "62.1371 mph"),
            ("10 m/s to km/h", "36 km/h"),
            ("30 knots to km/h", "55.56 km/h"),
            ("60 miles per hour to kilometres per hour", "96.5606 km/h"),
            ("1 kWh to J", "3,600,000 J"),
            ("1 kcal to kJ", "4.184 kJ"),
            ("100 W to hp", "0.134102 hp"),
            ("1 atm to psi", "14.6959 psi"),
            ("1 bar in kPa", "100 kPa"),
            ("1013 hPa to atm", "0.999753 atm"),
            ("180 deg to rad", "3.14159 rad"),
            ("pi rad to deg", "180°"),
            ("1 turn in degrees", "360°"),
            ("1 GHz in MHz", "1,000 MHz"),
            ("60 rpm to hz", "1 Hz"),
            ("10 N to lbf", "2.24809 lbf"),
            ("3000 mAh to Ah", "3 Ah"),
        ],
    );
}

#[test]
fn css() {
    check_display(
        &calc(),
        &[
            ("16px to rem", "1 rem"),
            ("2rem in px", "32 px"),
            ("1.5em to px", "24 px"),
            ("12 pt to px", "16 px"),
            ("1 in to px", "96 px"),
            ("24px to pt", "18 pt"),
        ],
    );
    let big = Calculator::new(Settings {
        css_root_font_size: 20.0,
        ..crate::settings()
    });
    check_display(&big, &[("2rem in px", "40 px"), ("10px to rem", "0.5 rem")]);
}

#[test]
fn time_units_and_durations() {
    check_display(
        &calc(),
        &[
            ("90 minutes in hours", "1.5 h"),
            ("1 day to hours", "24 h"),
            ("2 weeks in days", "14 d"),
            ("1 year to days", "365.243 d"),
            ("3600 s to min", "60 min"),
            ("1500 ms to s", "1.5 s"),
            ("2h 30m + 45m", "3h 15m"),
            ("1h 30min", "1h 30m"),
            ("90 min * 2", "3h"),
            ("1 day - 2 hours", "22h"),
            ("3 days + 12 h", "3d 12h"),
            ("2h 30m to minutes", "150 min"),
            ("1h 30m in hours and minutes", "1 h 30 min"),
            ("100000 s to d h min", "1 d 3 h 46.6667 min"),
        ],
    );
    check_kind(
        &calc(),
        &[
            ("90 minutes in hours", AnswerKind::Duration),
            ("2h 30m + 45m", AnswerKind::Duration),
            ("5 km to mi", AnswerKind::Unit),
        ],
    );
}

#[test]
fn arithmetic_with_units() {
    check_display(
        &calc(),
        &[
            ("5 km + 300 m", "5.3 km"),
            ("3 ft 4 in", "40 in"),
            ("2 km * 3", "6 km"),
            ("10 km / 2 h", "5 km/h"),
            ("100 km / 50 km", "2"),
            ("10 m * 5 m", "50 m²"),
            ("(2+3) kg", "5 kg"),
            ("10 °C + 5 °C", "15 °C"),
            ("60 km/h * 2 h", "120 km"),
            ("1 kW * 3 h to kWh", "3 kWh"),
            ("sqrt(16 m^2)", "4 m"),
            ("round(2.567 km, 1)", "2.6 km"),
            ("max(1 km, 500 m)", "1 km"),
        ],
    );
}

#[test]
fn raw_and_explanation() {
    check_raw(
        &calc(),
        &[
            ("5 km to mi", "3.10685596119"),
            ("100 f to c", "37.7777777778"),
        ],
    );
    check_explanation(
        &calc(),
        &[
            ("5 km to mi", "5 kilometres = 3.10686 miles"),
            ("1 mile in km", "1 mile = 1.60934 kilometres"),
            (
                "100 f to c",
                "100 degrees Fahrenheit = 37.7778 degrees Celsius",
            ),
            ("60 mph in km/h", "60 miles per hour = 96.5606 km/h"),
        ],
    );
}

#[test]
fn unit_errors() {
    check_none(
        &calc(),
        &[
            "5 km to kg",
            "5 km to",
            "5 km + 3 s",
            "5 km to hex",
            "km to mi",
            "5 to mi",
            "5 km to 3 mi",
            "100 c to ft in",
        ],
    );
}
