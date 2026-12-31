use serde_json::{Value, json};

fn toy() -> Value {
    json!({"nodes":[{"country":"A","product":"mine","capacity":1.0/12.0},
                    {"country":"A","product":"cell","capacity":1.0/12.0}],
           "finals":["cell"],"a":[["mine","cell",1]],"requirement":{"mine":1,"cell":1},"ncm":0.5})
}

fn states() -> Vec<Vec<f64>> {
    vec![
        vec![0.0, 0.0],
        vec![12.0, 0.0],
        vec![0.0, 12.0],
        vec![12.0, 12.0],
    ]
}

#[test]
fn stock_ramp_and_partial_loss() {
    let n = toy();
    let full = sc_model::evaluate(&n, &json!({"h":0,"sigma":0,"L":6}), &states()).unwrap();
    assert_eq!(full["highs"], "1.12.0");
    let lost = &full["states"][1];
    assert!(
        (lost["phi"].as_f64().unwrap() - 1.0).abs() < 1e-9,
        "a 12-month mine loss loses the year"
    );
    assert_eq!(
        lost["residual"].as_f64().unwrap().to_bits(),
        0,
        "residual is exactly +0.0"
    );
    let ramp = sc_model::evaluate(&n, &json!({"h":1,"sigma":0,"L":6}), &states()).unwrap();
    let phi = ramp["states"][1]["phi"].as_f64().unwrap();
    assert!(
        (phi - 11.0 / 12.0).abs() < 1e-9,
        "one month of stock covers one twelfth: {phi}"
    );
    for config in [
        json!({"h":1,"sigma":0.1,"L":6,"f":[0.4,1]}),
        json!({"h":0,"sigma":0.5,"L":6,"f":[0,1]}),
    ] {
        let out = sc_model::evaluate(&n, &config, &states()).unwrap();
        for row in out["states"].as_array().unwrap() {
            assert_eq!(row["status"], "optimal", "{config} {row}");
        }
    }
}

#[test]
fn off_grid_duration_is_refused() {
    let e =
        sc_model::evaluate(&toy(), &json!({"h":0,"sigma":0,"L":6}), &[vec![5.0, 0.0]]).unwrap_err();
    assert!(e.contains("block-end"), "{e}");
}
