/// Anchors for geometry items.
pub mod anchor;
mod arc;
mod circle;
mod ellipse;
mod elliptic_arc;
mod line;
mod parallelogram;
mod polygon;

pub use arc::*;
pub use circle::*;
pub use ellipse::*;
pub use elliptic_arc::*;
pub use line::*;
pub use parallelogram::*;
pub use polygon::*;

use super::{VItem, VPath, VStyled};

macro_rules! impl_vitem_from_shape {
    ($($shape:ty),* $(,)?) => {
        $(
            impl From<$shape> for VItem {
                fn from(value: $shape) -> Self {
                    VItem::new(VPath::from(value))
                }
            }

            impl From<VStyled<$shape>> for VItem {
                fn from(value: VStyled<$shape>) -> Self {
                    value.into_vitem()
                }
            }
        )*
    };
}

impl_vitem_from_shape!(
    Arc,
    ArcBetweenPoints,
    Circle,
    Ellipse,
    EllipticArc,
    Line,
    Parallelogram,
    Polygon,
    Rectangle,
    RegularPolygon,
    Square,
);
