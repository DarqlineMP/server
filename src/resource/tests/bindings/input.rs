//! Input bindings: action prompts.

use super::*;
use crate::test_support::Harness;

#[test]
fn an_action_prompt_goes_with_its_writer_or_its_action() {
    use crate::protocol::Outbound;
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let first = 0;
    let script = r#"
            function declare(name) return dlmp.register_action(name, "", nil) end
            function drop(name) return dlmp.unregister_action(name) end
            function show(id, name) return dlmp.show_action_prompt(dlmp.get_player(id), name, "Sit") end
            function hide(id) return dlmp.hide_action_prompt(dlmp.get_player(id)) end
            function hide_of(id, name) return dlmp.hide_action_prompt(dlmp.get_player(id), name) end
            function to_root(name) return (pcall(dlmp.show_action_prompt, dlmp.root, name, "Sit")) end
            function empty(id, name) return dlmp.show_action_prompt(dlmp.get_player(id), name, " ") end
        "#;
    let mut start = |name: &str| h.run_in_dispatch(|h| start_probed(h, name, script)).0.0;
    let (a, b, c) = (start("a"), start("b"), start("c"));

    let call = |h: &mut Harness, id: crate::resource::ResourceId, code: String| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code.as_str())
                .eval::<(Option<bool>, Option<String>)>()
                .expect("eval")
        })
    };
    let stop = |h: &mut Harness, id: crate::resource::ResourceId| h.run_in_dispatch(|h| h.stop_resource(id)).1;
    let hidden = |sends: &[crate::session::Send]| {
        sends
            .iter()
            .filter(|s| matches!(s.packet, Outbound::ActionPrompt { active: false, .. }))
            .count()
    };
    let show = format!("return show({first}, 'sit')");

    call(&mut h, a, "return declare('sit')".into());
    let ((ok, err), sends) = call(&mut h, a, format!("return show({first}, 'nope')"));
    assert_eq!(ok, None, "no such action");
    assert!(err.is_some());
    assert!(sends.is_empty());
    let ((ok, _), _) = call(&mut h, a, format!("return empty({first}, 'sit')"));
    assert_eq!(ok, None, "no text");
    let ((ok, _), _) = call(&mut h, a, "return to_root('sit')".into());
    assert_eq!(ok, Some(false), "one player's: the root raises");

    let ((ok, _), sends) = call(&mut h, a, show.clone());
    assert_eq!(ok, Some(true));
    assert!(matches!(sends[0].packet, Outbound::ActionPrompt { active: true, .. }));
    let ((ok, _), sends) = call(&mut h, a, format!("return hide({first})"));
    assert_eq!(ok, Some(true));
    assert_eq!(hidden(&sends), 1, "taken down from Lua");

    // Naming its action, a caller takes down that prompt and no other.
    call(&mut h, a, "return declare('stand')".into());
    call(&mut h, a, show.clone());
    let ((ok, _), sends) = call(&mut h, a, format!("return hide_of({first}, 'stand')"));
    assert_eq!((ok, hidden(&sends)), (Some(true), 0), "another action's prompt stays");
    let ((ok, err), _) = call(&mut h, a, format!("return hide_of({first}, 'nope')"));
    assert!(ok.is_none() && err.is_some(), "no such action");
    let ((ok, _), sends) = call(&mut h, a, format!("return hide_of({first}, 'sit')"));
    assert_eq!((ok, hidden(&sends)), (Some(true), 1));
    call(&mut h, a, "return drop('stand')".into());

    call(&mut h, a, show.clone());
    let (_, sends) = call(&mut h, a, "return drop('sit')".into());
    assert_eq!(hidden(&sends), 1, "taken down with its action");

    // The prompt of another resource's action: the action's owner stops.
    call(&mut h, a, "return declare('sit')".into());
    call(&mut h, b, show.clone());
    let sends = stop(&mut h, a);
    assert_eq!(hidden(&sends), 1, "the action is gone with its owner");

    // The writer stops: the action of another resource stays, the prompt goes.
    call(&mut h, c, "return declare('sit')".into());
    call(&mut h, b, show);
    let sends = stop(&mut h, b);
    assert_eq!(hidden(&sends), 1, "the writer's stop takes down its prompt");
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::ActionRemove { .. })),
        "the action stays with its owner"
    );
}
