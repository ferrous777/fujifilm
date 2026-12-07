//! Maps Fujifilm simulations to Adobe Camera Matching profile names.

use crate::recipe::Simulation;

/// The Adobe Camera Raw profile used in the `crs:CameraProfile` tag.
/// These strings must match what Camera Raw and Lightroom recognise.
pub fn camera_profile(simulation: Simulation) -> &'static str {
    match simulation {
        Simulation::Provia => "Camera PROVIA/Standard",
        Simulation::Velvia => "Camera Velvia/Vivid",
        Simulation::Astia => "Camera ASTIA/Soft",
        Simulation::ClassicChrome => "Camera CLASSIC CHROME",
        Simulation::ClassicNegative => "Camera CLASSIC Neg",
        Simulation::ProNegHi => "Camera PRO Neg. Hi",
        Simulation::ProNegStd => "Camera PRO Neg. Std",
        Simulation::Eterna => "Camera ETERNA/Cinema",
        Simulation::EternaBleachBypass => "Camera BLEACH BYPASS",
        Simulation::Acros => "Camera ACROS",
        Simulation::AcrosYe => "Camera ACROS+Ye FILTER",
        Simulation::AcrosR => "Camera ACROS+R FILTER",
        Simulation::AcrosG => "Camera ACROS+G FILTER",
        Simulation::Monochrome => "Camera MONOCHROME",
        Simulation::MonochromeYe => "Camera MONOCHROME+Ye FILTER",
        Simulation::MonochromeR => "Camera MONOCHROME+R FILTER",
        Simulation::MonochromeG => "Camera MONOCHROME+G FILTER",
        Simulation::RealaAce => "Camera REALA ACE",
        Simulation::NostalgicNegative => "Camera NOSTALGIC Neg",
        Simulation::Sepia => "Camera Sepia",
    }
}

/// True for black-and-white simulations, which skip colour-only adjustments.
pub fn is_monochrome(simulation: Simulation) -> bool {
    matches!(
        simulation,
        Simulation::Acros
            | Simulation::AcrosYe
            | Simulation::AcrosR
            | Simulation::AcrosG
            | Simulation::Monochrome
            | Simulation::MonochromeYe
            | Simulation::MonochromeR
            | Simulation::MonochromeG
            | Simulation::Sepia
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_simulation_has_a_profile() {
        for sim in Simulation::ALL {
            assert!(camera_profile(sim).starts_with("Camera "), "{sim}");
        }
    }

    #[test]
    fn monochrome_set() {
        assert!(is_monochrome(Simulation::Acros));
        assert!(is_monochrome(Simulation::MonochromeR));
        assert!(is_monochrome(Simulation::Sepia));
        assert!(!is_monochrome(Simulation::ClassicChrome));
        assert!(!is_monochrome(Simulation::EternaBleachBypass));
        assert_eq!(
            Simulation::ALL
                .iter()
                .filter(|s| is_monochrome(**s))
                .count(),
            9
        );
    }

    #[test]
    fn known_profiles() {
        assert_eq!(
            camera_profile(Simulation::ClassicChrome),
            "Camera CLASSIC CHROME"
        );
        assert_eq!(camera_profile(Simulation::AcrosR), "Camera ACROS+R FILTER");
    }
}
