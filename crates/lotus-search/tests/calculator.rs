use lotus_search::calculator::calculate;

#[test]
fn explicit_constants_and_constant_expressions_are_calculations() {
    assert_eq!(calculate("=pi").expect("explicit pi").value, "3.1415926536");
    assert_eq!(calculate("=e").expect("explicit e").value, "2.7182818285");
    assert_eq!(
        calculate("cos(pi)").expect("constant expression").value,
        "-1"
    );
}

#[test]
fn application_names_and_commands_remain_search_queries() {
    for query in ["e", "pi", "Calculator", "Chrome", "> Show Desktop"] {
        assert!(
            calculate(query).is_none(),
            "unexpected calculation for {query}"
        );
    }
}

#[test]
fn invalid_non_finite_and_oversized_expressions_do_not_produce_results() {
    for query in [
        "1/0",
        "sqrt(-1)",
        "1+",
        "unknown(2)",
        "print(2)",
        "= ",
        "=1e999",
    ] {
        assert!(
            calculate(query).is_none(),
            "unexpected calculation for {query}"
        );
    }
    assert!(calculate(&format!("={}1", "1+".repeat(100))).is_none());
}

#[test]
fn small_nonzero_values_are_not_rounded_to_zero() {
    assert_eq!(calculate("=1e-16").unwrap().value, "1e-16");
    assert_eq!(calculate("=-1e-16").unwrap().value, "-1e-16");
    assert_eq!(calculate("=-0").unwrap().value, "0");
}

#[test]
fn scientific_exponents_accept_both_letter_cases() {
    for query in ["=1e3", "=1E3", "=1E+3"] {
        assert_eq!(calculate(query).expect(query).value, "1000");
    }
    assert!(calculate("=E").is_none());
}
