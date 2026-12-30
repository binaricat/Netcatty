use super::*;

#[::core::prelude::v1::test]
fn notes_preview_math_bounds_and_untrusted_tex_stay_literal() {
    assert!(parse(r"\frac{1}{1+\frac{1}{x}}+\sqrt{\alpha_i^{2}}").is_some());
    for input in [
        r"\frac{",
        r"\href{url}{label}",
        r"\includegraphics{x}",
        r"\leftunknown",
        r"\def{x}",
        "x^",
        "{a",
        "a}",
    ] {
        assert!(parse(input).is_none(), "{input}");
    }
    assert!(parse(&format!("{}x{}", "{".repeat(2000), "}".repeat(2000))).is_none());
    assert!(parse(&"x".repeat(257)).is_none());
}

#[::core::prelude::v1::test]
fn notes_preview_math_scripts_bind_to_the_base_in_either_order() {
    assert_eq!(parse("x^2_i"), parse("x_i^2"));
    let Some(Atom::Row(items)) = parse("ax_i^2") else {
        panic!()
    };
    assert!(
        matches!(items.as_slice(), [Atom::Variable('a'),Atom::Scripts{base,upper:Some(_),lower:Some(_)}] if **base == Atom::Variable('x'))
    );
    assert!(parse("f'(x) + x''").is_some());
    assert!(parse(
        r"\sum_{i=1}^n \frac{\alpha_i}{\sqrt[3]{x_i}} \times \left\lVert v \right\rVert"
    )
    .is_some());
    for bad in ["x^2^3", "x_i_j", "x^^2", "_a", "x_'", "x^", r"\sqrt[n]{x}"] {
        assert!(parse(bad).is_none(), "{bad}");
    }
}

#[::core::prelude::v1::test]
fn notes_preview_math_preserves_matrix_order_and_rejects_unbalanced_environments() {
    let Some(Atom::Row(items)) = parse(r"\begin{pmatrix}a&b\\c&d\end{pmatrix}^{-1}") else {
        panic!()
    };
    let [Atom::Scripts {
        base,
        upper: Some(_),
        lower: None,
    }] = items.as_slice()
    else {
        panic!()
    };
    let Atom::Matrix { rows, fences, .. } = base.as_ref() else {
        panic!()
    };
    assert_eq!(fences, &("(", ")"));
    assert_eq!(
        rows,
        &[
            vec![parse("a").unwrap(), parse("b").unwrap()],
            vec![parse("c").unwrap(), parse("d").unwrap()]
        ]
    );
    assert!(
        parse(r"\begin{matrix}1 & \begin{bmatrix}2\\3\end{bmatrix}\\4&5\\\end{matrix}").is_some()
    );
    let Some(Atom::Row(items)) = parse(r"\begin{bmatrix}1&&3\\&5\end{bmatrix}") else {
        panic!()
    };
    let [Atom::Matrix { rows, .. }] = items.as_slice() else {
        panic!()
    };
    assert_eq!(rows[0].len(), 3);
    assert_eq!(rows[0][1], Atom::Row(Vec::new()));
    assert_eq!(rows[1][0], Atom::Row(Vec::new()));
    assert_eq!(rows[1][1], parse("5").unwrap());
    for bad in [
        r"\begin{pmatrix}1\end{matrix}",
        r"\begin{matrix}x",
        r"a&b",
        r"\end{matrix}",
        r"\begin{matrix}1&{2\end{matrix}",
    ] {
        assert!(parse(bad).is_none(), "{bad}");
    }
    for separator in ["&", r"\\"] {
        let cells = vec!["x"; 17].join(separator);
        assert!(parse(&format!(r"\begin{{matrix}}{cells}\end{{matrix}}")).is_none());
    }
}

#[::core::prelude::v1::test]
fn notes_preview_math_environments_and_plain_text_are_bounded() {
    for env in [
        "cases", "rcases", "dcases", "drcases", "aligned", "gathered",
    ] {
        let input =
            format!(r"\begin{{{env}}}x&\text{{条件 \& 50\%}}\\y&\text{{otherwise}}\end{{{env}}}");
        assert!(parse(&input).is_some(), "{env}");
    }
    assert_eq!(
        parse(r"\text{if }"),
        Some(Atom::Row(vec![Atom::Text("if\u{a0}".into())]))
    );
    for input in [
        r"\begin{aligned}a&b\end{cases}",
        r"\text{bad",
        r"\text{\href{x}{y}}",
        r"\text{a&b}",
    ] {
        assert!(parse(input).is_none());
    }
    assert!(parse(&format!(r"\text{{{}}}", "x".repeat(257))).is_none());
}
