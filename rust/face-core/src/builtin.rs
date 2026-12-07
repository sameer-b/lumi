//! Packaged Face resources embedded in the native application.
pub(crate) const FACES: &[&str] = &[
    include_str!("../../../src/lumi/face_data/color-confetti.json"),
    include_str!("../../../src/lumi/face_data/color-lagoon.json"),
    include_str!("../../../src/lumi/face_data/color-sunrise.json"),
    include_str!("../../../src/lumi/face_data/compact-stats.json"),
    include_str!("../../../src/lumi/face_data/default-performance.json"),
    include_str!("../../../src/lumi/face_data/glass-glacier.json"),
    include_str!("../../../src/lumi/face_data/glass-midnight.json"),
    include_str!("../../../src/lumi/face_data/glass-orchid.json"),
    include_str!("../../../src/lumi/face_data/maximal-command.json"),
    include_str!("../../../src/lumi/face_data/maximal-festival.json"),
    include_str!("../../../src/lumi/face_data/minimal-clock.json"),
    include_str!("../../../src/lumi/face_data/minimal-focus.json"),
    include_str!("../../../src/lumi/face_data/minimal-paper.json"),
    include_str!("../../../src/lumi/face_data/rgb-arcade.json"),
    include_str!("../../../src/lumi/face_data/rgb-pulse.json"),
    include_str!("../../../src/lumi/face_data/rgb-spectrum.json"),
    include_str!("../../../src/lumi/face_data/telemetry.json"),
];

pub(crate) fn artwork(digest: &str) -> Option<&'static [u8]> {
    match digest {
        "0e028d53d7f5614aa62edc8d9bd4504245fb7f21b3e3dcb3a4f596e5aed57d73" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/0e028d53d7f5614aa62edc8d9bd4504245fb7f21b3e3dcb3a4f596e5aed57d73.png"
        )),
        "1cb57dcec717b47390737a80962f8001fb8b9025b6c9424a3123e10239e7e6f2" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/1cb57dcec717b47390737a80962f8001fb8b9025b6c9424a3123e10239e7e6f2.png"
        )),
        "37ca7c4a869f1ba7c636387b067a568975f30eadb9c87794fa931cf1f65a041c" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/37ca7c4a869f1ba7c636387b067a568975f30eadb9c87794fa931cf1f65a041c.png"
        )),
        "425be5b79d6d9c6e8d9a4e72667c74ffdac88a8c7fc08d0ceccd4a0a1670cc28" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/425be5b79d6d9c6e8d9a4e72667c74ffdac88a8c7fc08d0ceccd4a0a1670cc28.png"
        )),
        "43ef9d65c2f7d89144698c7dc2f41e9002913f131055e88807aa2920c626d35f" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/43ef9d65c2f7d89144698c7dc2f41e9002913f131055e88807aa2920c626d35f.png"
        )),
        "457ec1ba2171a794bb1c1bdd686a79c1f94542e3bacc4d1ef9db88f40297ff4e" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/457ec1ba2171a794bb1c1bdd686a79c1f94542e3bacc4d1ef9db88f40297ff4e.png"
        )),
        "46a4d67eb44bc6f0e1d731d48e11d2e1e9a60bb7dbb8eb25650672688afb0832" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/46a4d67eb44bc6f0e1d731d48e11d2e1e9a60bb7dbb8eb25650672688afb0832.png"
        )),
        "4ab54739e9a05cc02b5e2797d568df6160ad412bab5b1d5f1808249b33309bb8" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/4ab54739e9a05cc02b5e2797d568df6160ad412bab5b1d5f1808249b33309bb8.png"
        )),
        "540dc9f8f5141dc7450631b85e43e30488612e097bfee337d0d7f882ef4e5679" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/540dc9f8f5141dc7450631b85e43e30488612e097bfee337d0d7f882ef4e5679.png"
        )),
        "596a871a66527b54c79273f31d3596e74a1674ecacc91db5d0381bb06393d8ab" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/596a871a66527b54c79273f31d3596e74a1674ecacc91db5d0381bb06393d8ab.png"
        )),
        "61f403a3764e3df3b0b07b8b3c61e75a180b3c342fedac044b579639f6653586" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/61f403a3764e3df3b0b07b8b3c61e75a180b3c342fedac044b579639f6653586.png"
        )),
        "6382d25f4652e639c95a379421eae0a5207f323412b403917b2ee7e42168b1d7" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/6382d25f4652e639c95a379421eae0a5207f323412b403917b2ee7e42168b1d7.png"
        )),
        "77eae933192465f29404f745920469dae8cfca475031ab25e05fe8ad287464b2" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/77eae933192465f29404f745920469dae8cfca475031ab25e05fe8ad287464b2.png"
        )),
        "87be651214ae9d92f63e0edd7bfc3e84cae2b6a62faa23d23b96454cdd00acba" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/87be651214ae9d92f63e0edd7bfc3e84cae2b6a62faa23d23b96454cdd00acba.png"
        )),
        "929f7716103e1b634af2ae80037ce66eb2bc6b1fb2890a002f222cdd97e59da7" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/929f7716103e1b634af2ae80037ce66eb2bc6b1fb2890a002f222cdd97e59da7.png"
        )),
        "a7884858c0eada8320f8fe7bbd3698a742d13307fdf3ca796581d2ef1ade48e8" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/a7884858c0eada8320f8fe7bbd3698a742d13307fdf3ca796581d2ef1ade48e8.png"
        )),
        "aacc978771b0eb923406707ac6848d4146a5bac377e808f82d499ea36c2225df" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/aacc978771b0eb923406707ac6848d4146a5bac377e808f82d499ea36c2225df.png"
        )),
        "b75bc8f46e463d8f2b0074ba6a7512d1fbc216f82e38228d161a2ab45b8ab83e" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/b75bc8f46e463d8f2b0074ba6a7512d1fbc216f82e38228d161a2ab45b8ab83e.png"
        )),
        "d4ca4f84c9dc697d7d989fa5857ac002312cbbb55640f143e7a41c5a35e2a20f" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/d4ca4f84c9dc697d7d989fa5857ac002312cbbb55640f143e7a41c5a35e2a20f.png"
        )),
        "df89633b2994398dfdb78c02eec87d285c07d90a00337ef268ac720573c5f8ba" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/df89633b2994398dfdb78c02eec87d285c07d90a00337ef268ac720573c5f8ba.png"
        )),
        "e9dad6313bc471828c5a12d7439351854f74ecfce14059375f041eb05403e366" => Some(include_bytes!(
            "../../../src/lumi/face_data/artwork/e9dad6313bc471828c5a12d7439351854f74ecfce14059375f041eb05403e366.png"
        )),
        _ => None,
    }
}
