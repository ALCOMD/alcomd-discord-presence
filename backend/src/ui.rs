use crate::{Activity, Settings, protocol::Status};
use serde_json::{Value, json};

pub(crate) fn document(
    locale: &str,
    settings: &Settings,
    mode: &str,
    status: Status,
    preview: Option<&Activity>,
    saved: bool,
) -> Value {
    let chinese = locale.starts_with("zh");
    let t = |en: &'static str, zh: &'static str| if chinese { zh } else { en };
    let connection = match status {
        _ if mode == "on_demand" => t("Off", "已关闭"),
        Status::Waiting => t("Waiting for Discord", "等待 Discord"),
        Status::Connecting => t("Connecting to Discord", "正在连接 Discord"),
        Status::Connected => t("Connected", "已连接"),
        Status::Publishing => t("Showing activity", "正在展示活动"),
        Status::ClientError => t(
            "Discord connection failed. Retrying.",
            "Discord 连接失败，正在重试。",
        ),
    };
    let details = match preview {
        Some(activity) => match &activity.state {
            Some(state) => format!("{} · {state}", activity.details),
            None => activity.details.clone(),
        },
        None => t("No active Unity session", "当前没有 Unity 会话").to_owned(),
    };
    let mut nodes = vec![
        json!({"type":"detail", "id":"connection", "label":t("Discord status", "Discord 状态"), "value":connection}),
        json!({"type":"detail", "id":"preview", "label":t("Preview", "预览"), "value":details}),
        json!({"type":"section", "id":"privacy", "title":t("What to show in Discord", "在 Discord 中显示的内容"), "children":[
            {"type":"form", "id":"settings", "children":[
                {"type":"checkbox","id":"show","label":t("Show Unity activity in Discord", "在 Discord 中显示 Unity 活动"),"checked":mode != "on_demand"},
                {"type":"checkbox","id":"guiOnly","label":t("Only while a GUI is connected", "仅在 GUI 连接时显示"),"checked":mode == "follow_gui"},
                {"type":"checkbox","id":"project","label":t("Project name", "项目名"),"checked":settings.project},
                {"type":"checkbox","id":"version","label":t("Unity version", "Unity 版本"),"checked":settings.version},
                {"type":"checkbox","id":"count","label":t("Editor count", "编辑器数量"),"checked":settings.count},
                {"type":"input","id":"custom","label":t("Custom text (up to 128 characters)", "自定义文本（最多 128 个字符）"),"value":settings.custom, "required":false},
                {"type":"button","id":"save","label":t("Save", "保存"),"action":"save","disabled":false}
            ]}
        ]}),
    ];
    if saved {
        nodes.push(json!({"type":"text","id":"feedback","text":t("Saved", "已保存")}));
    }
    json!({"nodes":nodes})
}
