use super::*;
use crate::{Panel, Widget};

fn dispatch_fixtures() -> Vec<DispatchView> {
    vec![fixtures::offer(), fixtures::active(), fixtures::accepted_one_carried(), fixtures::damaged_paid_dispatch(), fixtures::clean_paid_dispatch(), fixtures::new_offer(), DispatchView::Empty]
}

fn receiver_fixtures() -> Vec<ReceiverView> {
    vec![ReceiverView::Idle, fixtures::one_received(), fixtures::wrong_case(), fixtures::damaged_paid()]
}

fn assert_fits(p: &Panel) {
    assert!(p.overflowing().is_empty(), "overflow: {:?}", p.overflowing());
    for w in p.layout() {
        assert!(w.rect.min.is_finite() && w.rect.size.is_finite() && w.rect.size.cmpge(glam::DVec2::ZERO).all());
    }
}

#[test]
fn every_fixture_panel_fits_its_tier() {
    for v in dispatch_fixtures() {
        let p = dispatch_panel(&v);
        assert_eq!(p.tier(), Tier::M);
        assert_fits(&p);
    }
    for v in receiver_fixtures() {
        assert_fits(&receiver_panel(&v));
    }
}

#[test]
fn a_receipt_with_both_cases_saved_fits() {
    let r = fixtures::saved_receipt();
    assert_fits(&dispatch_panel(&DispatchView::Paid { receipt: r.clone() }));
    assert_fits(&receiver_panel(&ReceiverView::Receipt(r)));
}

#[test]
fn long_labels_are_cut_not_overflowing() {
    let long = "A very long case name that would run out of its box ".repeat(3);
    let mut v = fixtures::offer();
    if let DispatchView::Offer { rows, destination, title, .. } = &mut v {
        rows[0].label = long.clone();
        *destination = long.clone();
        *title = long.clone();
    }
    let p = dispatch_panel(&v);
    assert_fits(&p);
    for w in p.layout() {
        if let Widget::Label { text, .. } = w.widget {
            assert!(text.chars().count() <= 60, "{text}");
        }
    }
    let r = ReceiverView::Preview { accepted: vec![], rejected: vec![(CaseRow { kind: CaseKind::Hardware, label: long, state: CaseState::Waiting, condition: None }, RejectReason::NotInBay)], received_count: 0, needed: 2 };
    assert_fits(&receiver_panel(&r));
    assert_eq!(fit("short", 10), "short");
    assert_eq!(fit("abcdefghij", 8), "abcde...");
    assert_eq!(fit("ÄÖÜäöüÄÖÜ", 5).chars().count(), 5);
}

#[test]
fn button_actions_are_stable() {
    let enabled = |p: &Panel, a: &str| p.find(a).is_some_and(|w| w.widget.action().is_some());
    assert!(enabled(&dispatch_panel(&fixtures::offer()), "accept"));
    assert!(enabled(&dispatch_panel(&fixtures::new_offer()), "accept"));
    assert!(enabled(&dispatch_panel(&fixtures::damaged_paid_dispatch()), "next"));
    // While a job runs or none is open the button exists but cannot be pressed.
    assert!(!enabled(&dispatch_panel(&fixtures::active()), "accept"));
    assert!(!enabled(&dispatch_panel(&DispatchView::Empty), "accept"));
    assert_eq!(ACCEPT, "accept");
    assert_eq!(NEXT, "next");
}

#[test]
fn carried_is_never_shown_as_received() {
    let p = dispatch_panel(&fixtures::accepted_one_carried());
    let texts: Vec<_> = p.layout().iter().filter_map(|w| if let Widget::Label { text, .. } = w.widget { Some(text.clone()) } else { None }).collect();
    assert!(texts.iter().any(|t| t == "CARRIED"));
    assert!(!texts.iter().any(|t| t == "RECEIVED"));
}

#[test]
fn damaged_receipt_numbers_follow_the_jobs_rule() {
    let ReceiverView::Receipt(r) = fixtures::damaged_paid() else { unreachable!() };
    assert_eq!((r.base, r.bonus, r.total), (800, 70, 870));
    assert_eq!(credits_plus(70), "+70 cr");
}

#[test]
fn icons_are_finite_and_inside_their_box() {
    for size in [24.0, 48.0, 52.0] {
        for shapes in [lens_icon(size), nut_icon(size), clamp_icon(size, true), clamp_icon(size, false)] {
            assert!(!shapes.is_empty());
            for s in &shapes {
                let (a, b, c, d) = s.extent();
                assert!([a, b, c, d].iter().all(|v| v.is_finite()));
                assert!(s.inside(size, size), "{s:?}");
            }
        }
    }
    assert_ne!(clamp_geom(true), clamp_geom(false));
    assert_ne!(lens_geom(), nut_geom());
}

#[test]
fn bad_distance_is_not_a_number_on_screen() {
    assert_eq!(distance_text(f64::NAN), "-- m");
    assert_eq!(distance_text(850.0), "850 m");
    assert_eq!(distance_text(4200.0), "4.2 km");
}
