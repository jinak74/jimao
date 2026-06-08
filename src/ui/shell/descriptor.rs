#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogResourceId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorRule {

    OwnerDrawButtonSnap { cell_w: i32 },

    OwnerDrawButtonBottomRow { cell_w: i32 },

    RightAnchor,

    RightAnchorRuntimeAdjust {
        resource_dw: i32,
        resource_dh: i32,
        inset: Option<i32>,
        dy: i32,
        dh: i32,
    },

    Resource,

    ChildWindow,

    ButtonColumn { cell_w: i32 },

    ButtonColumnLast { cell_w: i32 },

    StatusLine,
}

pub const BUTTON: AnchorRule = AnchorRule::ButtonColumn {
    cell_w: super::geom::SDBTNANM_CELL_W_NARROW,
};

pub const BACK_BUTTON: AnchorRule = AnchorRule::ButtonColumnLast {
    cell_w: super::geom::SDBTNANM_CELL_W_NARROW,
};

pub const HEADING_ANCHOR: AnchorRule = AnchorRule::RightAnchorRuntimeAdjust {
    resource_dw: 1,
    resource_dh: 1,
    inset: None,
    dy: 7,
    dh: 1,
};

pub const LOW_HEADING_ANCHOR: AnchorRule = AnchorRule::RightAnchorRuntimeAdjust {
    resource_dw: 1,
    resource_dh: 1,
    inset: None,
    dy: 1,
    dh: 0,
};

pub const TALL_HEADING_ANCHOR: AnchorRule = AnchorRule::RightAnchorRuntimeAdjust {
    resource_dw: 1,
    resource_dh: 1,
    inset: None,
    dy: 7,
    dh: 0,
};

pub const MAP_TEXT_ANCHOR: AnchorRule = AnchorRule::RightAnchorRuntimeAdjust {
    resource_dw: 1,
    resource_dh: 1,
    inset: Some(14),
    dy: 0,
    dh: 0,
};

pub const MONITOR_ANCHOR: AnchorRule = AnchorRule::RightAnchorRuntimeAdjust {
    resource_dw: 1,
    resource_dh: 1,
    inset: Some(37),
    dy: 0,
    dh: 0,
};

pub const PANEL_CHILD_ANCHOR: AnchorRule = AnchorRule::RightAnchorRuntimeAdjust {
    resource_dw: 1,
    resource_dh: 1,
    inset: None,
    dy: 0,
    dh: 0,
};

impl AnchorRule {

    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "Resource" => Self::Resource,
            "ChildWindow" => Self::ChildWindow,
            "StatusLine" => Self::StatusLine,
            "RightAnchor" => Self::RightAnchor,
            "Button" => BUTTON,
            "BackButton" => BACK_BUTTON,
            "Heading" => HEADING_ANCHOR,
            "LowHeading" => LOW_HEADING_ANCHOR,
            "TallHeading" => TALL_HEADING_ANCHOR,
            "PanelChild" => PANEL_CHILD_ANCHOR,
            "MapText" => MAP_TEXT_ANCHOR,
            "Monitor" => MONITOR_ANCHOR,
            _ => return None,
        })
    }
}
