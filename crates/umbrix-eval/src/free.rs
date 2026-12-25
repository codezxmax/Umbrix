//! Frees long chains of values. In a linked list each node holds the next one, so forgetting
//! the first frees them all, one inside the other: with millions of them there would not be
//! enough stack. When it gets deep, the rest is freed one by one instead.
//!
//! The usual values pay only a look at the stack.

use crate::exec::stack_position;
use crate::value::Value;
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    /// Below this address of the stack, no more recursion. Zero where the size is not known.
    static DEEPEST: Cell<usize> = const { Cell::new(0) };
}

/// The current thread may use that much of its stack to free values one inside the other.
pub(crate) fn set_room(bytes: usize) {
    DEEPEST.set(stack_position().saturating_sub(bytes));
}

/// Something that holds values.
pub(crate) trait Holder {
    /// Gives up the ones that nobody else may be using.
    fn empty_into(&mut self, out: &mut Vec<Value>);
}

/// To call when a holder is freed.
#[inline(always)]
pub(crate) fn freeing(holder: &mut impl Holder) {
    if stack_position() < DEEPEST.get() {
        one_by_one(holder);
    }
}

#[cold]
#[inline(never)]
fn one_by_one(holder: &mut dyn Holder) {
    let mut pending = Vec::new();
    holder.empty_into(&mut pending);
    // Each one is empty when it is freed, so it takes nothing else with it.
    while let Some(v) = pending.pop() {
        match v {
            Value::List(l) => {
                if let Ok(items) = Rc::try_unwrap(l) {
                    pending.append(&mut items.into_inner());
                }
            }
            Value::Map(m) => {
                if let Ok(map) = Rc::try_unwrap(m) {
                    map.into_inner().empty_into(&mut pending);
                }
            }
            Value::Shape(s) => {
                if let Ok(mut shape) = Rc::try_unwrap(s) {
                    shape.empty_into(&mut pending);
                }
            }
            Value::Variant(v) => {
                if let Ok(mut variant) = Rc::try_unwrap(v) {
                    variant.empty_into(&mut pending);
                }
            }
            Value::Action(a) => {
                if let Ok(mut action) = Rc::try_unwrap(a) {
                    action.empty_into(&mut pending);
                }
            }
            simple => drop(simple),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Interpreter;

    /// Far longer than what the stack of the test would hold.
    #[test]
    fn long_chains_do_not_need_a_deep_stack() {
        let chains = [
            "estructura N { v: int, s: N? = nulo }\ndato x: N? = nulo\nbucle i en 0..400000 { x = N { v: i, s: x } }\nx = nulo\ndecir 1",
            "dato x: any = nulo\nbucle i en 0..400000 { x = { v: i, s: x } }\nx = nulo\ndecir 1",
            "opciones P { V, N(v: int, s: P) }\ndato x = P.V\nbucle i en 0..400000 { x = P.N(i, x) }\nx = P.V\ndecir 1",
            "dato x: any = 0\nbucle i en 0..400000 {\n fijo y = x\n x = \\() => y\n}\nx = 0\ndecir 1",
            "dato x: any = 0\nbucle i en 0..400000 { x = [{ y: x }] }\nx = 0\ndecir 1",
        ];
        for code in chains {
            let tokens = umbrix_lexer::Lexer::tokenize(code).unwrap();
            let program = umbrix_parser::Parser::parse(tokens).unwrap();
            let run = move || {
                super::set_room(256 * 1024);
                let mut interp = Interpreter::with_captured_output();
                interp.eval_program(&program).unwrap();
                interp.take_output()
            };
            let thread = std::thread::Builder::new().stack_size(4 * 1024 * 1024);
            assert_eq!(thread.spawn(run).unwrap().join().unwrap(), ["1"], "{code}");
        }
    }
}
