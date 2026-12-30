//! Intrinsic sizing of an attachment displayed as a replaced image in the conversation.
#[derive(Clone, Copy, Debug, Default)]
pub struct AiImageDimensions {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub ratio: Option<f32>,
}

impl AiImageDimensions {
    pub fn object_fit(self) -> gpui_kit::ObjectFit {
        if self.ratio.is_none() && (self.width.is_none() || self.height.is_none()) {
            gpui_kit::ObjectFit::Fill
        } else {
            gpui_kit::ObjectFit::Contain
        }
    }

    /// The original viewer uses fit-content. A ratio alone has no intrinsic width.
    pub fn preferred_width(&self) -> f32 {
        self.width
            .unwrap_or_else(|| match (self.height, self.ratio) {
                (Some(height), Some(ratio)) => height * ratio,
                (None, Some(_)) => 0.,
                _ => 300.,
            })
    }

    /// Fit the image to CSS max-width and max-height. With no intrinsic ratio,
    /// CSS constrains each axis on its own and supplies a 300 by 150 default.
    pub fn fit(&self, max_width: f32, max_height: f32) -> (f32, f32) {
        let ratio = self
            .width
            .zip(self.height)
            .and_then(|(w, h)| (w > 0. && h > 0.).then_some(w / h))
            .or(self.ratio);
        let Some(ratio) = ratio else {
            return (
                self.width.unwrap_or(300.).min(max_width),
                self.height.unwrap_or(150.).min(max_height),
            );
        };
        let width = self
            .width
            .or_else(|| self.height.map(|h| h * ratio))
            .unwrap_or(max_width)
            .min(max_width)
            .min(max_height * ratio);
        (width, width / ratio)
    }
}
