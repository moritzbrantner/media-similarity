//! Waiting for slow steps while a cancelled job can still stop.

use std::future::Future;
use std::sync::mpsc;
use std::time::Duration;

use super::recorder::IndexRunRecorder;

pub(super) async fn await_with_cancel<T>(
    future: impl Future<Output = T>,
    recorder: &IndexRunRecorder,
) -> Result<T, String> {
    tokio::pin!(future);
    loop {
        tokio::select! {
            output = &mut future => return Ok(output),
            _ = tokio::time::sleep(Duration::from_millis(50)) => {
                if recorder.is_cancelled() {
                    return Err("job cancelled".to_string());
                }
            }
        }
    }
}

pub(super) async fn await_blocking_with_cancel<T>(
    run: impl FnOnce() -> T + Send + 'static,
    recorder: &IndexRunRecorder,
) -> Result<T, String>
where
    T: Send + 'static,
{
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = sender.send(run());
    });
    loop {
        match receiver.try_recv() {
            Ok(output) => return Ok(output),
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err("blocking index task ended without a result".to_string());
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if recorder.is_cancelled() {
            return Err("job cancelled".to_string());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
