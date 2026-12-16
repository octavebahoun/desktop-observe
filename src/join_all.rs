use std::future::{poll_fn, Future};
use std::pin::Pin;
use std::task::Poll;

// Minimal join_all: polls every future on each wake, so independent
// network waits overlap instead of adding up. Results keep input order.
pub async fn join_all<T>(
    futs: Vec<Pin<Box<dyn Future<Output = T> + Send>>>,
) -> Vec<T> {
    let mut futs = futs;
    let mut outs: Vec<Option<T>> = (0..futs.len()).map(|_| None).collect();
    let mut remaining = futs.len();
    poll_fn(|cx| {
        for (i, f) in futs.iter_mut().enumerate() {
            if outs[i].is_none() {
                if let Poll::Ready(v) = f.as_mut().poll(cx) {
                    outs[i] = Some(v);
                    remaining -= 1;
                }
            }
        }
        if remaining == 0 {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    outs.into_iter().map(|o| o.expect("join_all slot filled")).collect()
}
