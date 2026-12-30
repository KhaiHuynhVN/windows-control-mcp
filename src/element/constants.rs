use windows::Win32::UI::Accessibility::{
    UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_HasKeyboardFocusPropertyId,
    UIA_IsEnabledPropertyId, UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId, UIA_NamePropertyId, UIA_NativeWindowHandlePropertyId,
    UIA_PROPERTY_ID, UIA_SelectionItemIsSelectedPropertyId, UIA_ToggleToggleStatePropertyId,
    UIA_ValueValuePropertyId,
};

pub const FIRST_CONTROL_TYPE_ID: i32 = 50_000;

pub const ROLE_NAMES: [&str; 41] = [
    "Button",
    "Calendar",
    "CheckBox",
    "ComboBox",
    "Edit",
    "Link",
    "Image",
    "ListItem",
    "List",
    "Menu",
    "MenuBar",
    "MenuItem",
    "ProgressBar",
    "RadioButton",
    "ScrollBar",
    "Slider",
    "Spinner",
    "StatusBar",
    "Tab",
    "TabItem",
    "Text",
    "ToolBar",
    "ToolTip",
    "Tree",
    "TreeItem",
    "Custom",
    "Group",
    "Thumb",
    "DataGrid",
    "DataItem",
    "Document",
    "SplitButton",
    "Window",
    "Pane",
    "Header",
    "HeaderItem",
    "Table",
    "TitleBar",
    "Separator",
    "SemanticZoom",
    "AppBar",
];

pub const UNKNOWN_ROLE: &str = "Unknown";

pub const INTERACTIVE_ROLES: [&str; 16] = [
    "Button",
    "CheckBox",
    "ComboBox",
    "Edit",
    "Link",
    "ListItem",
    "MenuItem",
    "RadioButton",
    "Slider",
    "Spinner",
    "TabItem",
    "TreeItem",
    "DataItem",
    "Document",
    "SplitButton",
    "HeaderItem",
];

pub const DECORATIVE_ROLES: [&str; 4] = ["ScrollBar", "Thumb", "Separator", "TitleBar"];

pub const TEXT_ROLES: [&str; 2] = ["Document", "Edit"];

pub const ROLES_THAT_TAKE_NO_TEXT: [&str; 8] = [
    "Button",
    "CheckBox",
    "ComboBox",
    "Link",
    "RadioButton",
    "Slider",
    "SplitButton",
    "TabItem",
];

pub const FRAMEWORKS_THAT_SELECT_LATE: [&str; 2] = ["Chrome", "Gecko"];

pub const FRAMEWORK_THAT_RUNS_PARAGRAPHS_TOGETHER: &str = "Gecko";

pub const FRAMEWORK_THAT_FREEZES_WHILE_LISTING_VISIBLE_LINES: &str = "Chrome";

pub const CLASS_THAT_CUTS_LONG_ANSWERS: &str = "_WwG";

pub const ADDRESS_OF_PDF_VIEWER: &str = "chrome-extension://mhjfbmdgcfjbbpaeojofohoefgiehjai";

pub const BROWSER_DIALOG_BUTTON_CLASS: &str = "MdTextButton";

pub const BROWSER_ADDRESS_BAR_CLASS: &str = "OmniboxViewViews";

pub const MOST_TIMES_SMALLER_THAN_LARGEST_TEXT: u64 = 3;

pub const ITEM_ROLES: [&str; 4] = ["DataItem", "ListItem", "TabItem", "TreeItem"];

pub const ROLES_THAT_HOLD_OTHER_CONTROLS: [&str; 5] =
    ["DataItem", "Document", "HeaderItem", "ListItem", "TreeItem"];

pub const VAGUE_ROLES: [&str; 2] = ["Pane", "Window"];

pub const DOCUMENT_ROLE: &str = "Document";

pub const LIST_ITEM_ROLE: &str = "ListItem";

pub const LINK_ROLE: &str = "Link";

pub const SPLIT_BUTTON_ROLE: &str = "SplitButton";

pub const ROLES_WITHOUT_OWN_CONTENT: [&str; 7] = [
    "Button",
    "CheckBox",
    "Edit",
    "Image",
    "Link",
    "RadioButton",
    "Text",
];

pub const CACHED_PROPERTIES: [UIA_PROPERTY_ID; 14] = [
    UIA_NativeWindowHandlePropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_NamePropertyId,
    UIA_ControlTypePropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_AutomationIdPropertyId,
    UIA_ValueValuePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
];
