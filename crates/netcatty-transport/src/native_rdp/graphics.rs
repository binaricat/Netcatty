//! Keep the session's own decoded image as the source of truth. A sparse
//! update need not copy every pixel between two distant damaged rectangles.
use super::*;
use ironrdp_egfx::client::{GraphicsPipelineClient, GraphicsPipelineHandler};
use ironrdp_pdu::geometry::{InclusiveRectangle as Rect, Rectangle};
use ironrdp_session::ActiveStage;

struct Graphics;
impl GraphicsPipelineHandler for Graphics {}

pub(super) fn pipeline() -> GraphicsPipelineClient {
    // IronRDP composites ClearCodec, progressive and surface commands. With
    // no AVC decoder it filters out AVC capabilities before negotiation.
    GraphicsPipelineClient::new(Box::new(Graphics), None)
}

pub(super) fn frame_completed(stage: &ActiveStage, count: &mut u32) -> bool {
    let next = stage
        .get_dvc::<GraphicsPipelineClient>()
        .map_or(0, |channel| channel.processor().total_frames_decoded());
    let previous = std::mem::replace(count, next);
    next != previous && next != 0
}

fn area(rect: &Rect) -> u64 {
    (u64::from(rect.right.saturating_sub(rect.left)) + 1)
        * (u64::from(rect.bottom.saturating_sub(rect.top)) + 1)
}

fn regions(bounds: Rect, mut damage: Vec<Rect>) -> Vec<Rect> {
    // Only split when the measured damage covers the reported bounds and
    // saves at least half the bytes. Keep queue pressure bounded.
    if (2..=16).contains(&damage.len())
        && damage.iter().map(area).sum::<u64>() * 2 < area(&bounds)
        && damage.iter().cloned().reduce(|a, b| a.union(&b)).as_ref() == Some(&bounds)
    {
        return damage;
    }
    damage.clear();
    damage.push(bounds);
    damage
}

fn extract(image: &DecodedImage, mut rect: Rect) -> Option<RgbaFrame> {
    rect.right = rect.right.min(image.width().checked_sub(1)?);
    rect.bottom = rect.bottom.min(image.height().checked_sub(1)?);
    if rect.left > rect.right || rect.top > rect.bottom {
        return None;
    }
    let row = usize::from(rect.width()) * 4;
    let stride = usize::from(image.width()) * 4;
    let src = image.data_for_rect(&rect);
    let pixels = if row == stride || rect.top == rect.bottom {
        Bytes::copy_from_slice(src)
    } else {
        let mut bytes = Vec::with_capacity(row * usize::from(rect.height()));
        for line in src.chunks(stride) {
            bytes.extend_from_slice(&line[..row]);
        }
        Bytes::from(bytes)
    };
    Some(RgbaFrame {
        width: image.width().into(),
        height: image.height().into(),
        dirty_rect: Some((
            rect.left.into(),
            rect.top.into(),
            rect.width().into(),
            rect.height().into(),
        )),
        pixels,
        jpeg_passthrough: None,
    })
}

pub(super) async fn publish(
    image: &DecodedImage,
    bounds: Rect,
    damage: Vec<Rect>,
    complete: bool,
    events: &async_channel::Sender<RemoteDesktopEvent>,
    cancel: &CancellationToken,
) -> bool {
    use RemoteDesktopEvent::{Frame, FrameBegin, FrameEnd};
    let send = |event| async move {
        tokio::select! {
            _ = cancel.cancelled() => false,
            r = events.send(event) => r.is_ok(),
        }
    };
    if complete && !send(FrameBegin).await {
        return false;
    }
    for region in regions(bounds, damage) {
        if let Some(frame) = extract(image, region) {
            if !send(Frame(frame)).await {
                return false;
            }
        }
    }
    !complete || send(FrameEnd).await
}

#[cfg(test)]
#[path = "graphics/tests.rs"]
mod tests;
