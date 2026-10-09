use std::time::{Duration, Instant};

use lotus_core::notification::{NotificationCount, count_from_description};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, IUIAutomationTreeWalker,
};

use super::discovery;

const DISCORD_SCAN_BUDGET: Duration = Duration::from_millis(200);
const DISCORD_NODE_BUDGET: usize = 1_024;
const DISCORD_MAX_DEPTH: usize = 64;

pub fn badge_count(automation_id: &str, description: &str) -> Option<NotificationCount> {
    count_from_description(description).map(|mut count| {
        count.is_lower_bound |= is_discord(automation_id);
        count
    })
}

pub fn discord_badge_count(automation: &IUIAutomation, automation_id: &str) -> Option<u32> {
    let executable_name = match automation_id {
        "Appid: com.squirrel.Discord.Discord" => "Discord.exe",
        "Appid: com.squirrel.DiscordCanary.DiscordCanary" => "DiscordCanary.exe",
        _ => return None,
    };
    let deadline = Instant::now() + DISCORD_SCAN_BUDGET;
    let mut remaining = DISCORD_NODE_BUDGET;
    discovery::discord_windows(executable_name, deadline)
        .into_iter()
        .find_map(|window| {
            discord_window_badge_count(automation, window, &mut remaining, deadline)
        })
}

/// Walk lazily rather than asking the provider to materialize its entire tree.
/// Exhausted discovery leaves the taskbar's lower-bound evidence available.
fn discord_window_badge_count(
    automation: &IUIAutomation,
    window: HWND,
    remaining: &mut usize,
    deadline: Instant,
) -> Option<u32> {
    if *remaining == 0 || Instant::now() >= deadline {
        return None;
    }
    // SAFETY: The handle was discovered synchronously; stale handles fail the query.
    let root = unsafe { automation.ElementFromHandle(window) }.ok()?;
    let walker = unsafe { automation.RawViewWalker() }.ok()?;
    let mut element = unsafe { walker.GetFirstChildElement(&root) }.ok()?;
    let mut ancestors = Vec::new();
    loop {
        if *remaining == 0 || Instant::now() >= deadline {
            return None;
        }
        *remaining -= 1;
        if let Some(count) = discord_element_badge_count(&walker, &element) {
            return Some(count);
        }
        if ancestors.len() + 1 < DISCORD_MAX_DEPTH
            && let Ok(child) = unsafe { walker.GetFirstChildElement(&element) }
        {
            ancestors.push(element);
            element = child;
            continue;
        }
        loop {
            if Instant::now() >= deadline {
                return None;
            }
            if let Ok(sibling) = unsafe { walker.GetNextSiblingElement(&element) } {
                element = sibling;
                break;
            }
            element = ancestors.pop()?;
        }
    }
}

fn discord_element_badge_count(
    walker: &IUIAutomationTreeWalker,
    element: &IUIAutomationElement,
) -> Option<u32> {
    let value = unsafe { element.CurrentName() }.ok()?.to_string();
    let count = value.parse::<u32>().ok()?;
    let parent = unsafe { walker.GetParentElement(element) }.ok()?;
    unsafe { parent.CurrentClassName() }
        .ok()?
        .to_string()
        .starts_with("lowerBadge_")
        .then_some(count)
}

pub fn is_discord(automation_id: &str) -> bool {
    automation_id.starts_with("Appid: com.squirrel.Discord")
}

pub fn is_supported_application(automation_id: &str, name: &str) -> bool {
    is_discord(automation_id)
        || automation_id.to_ascii_lowercase().contains("slack")
        || taskbar_display_name(name).eq_ignore_ascii_case("Slack")
}

pub fn taskbar_display_name(name: &str) -> &str {
    name.rsplit_once(" - ")
        .filter(|(_, suffix)| {
            suffix.ends_with("running window") || suffix.ends_with("running windows")
        })
        .map_or(name, |(display_name, _)| display_name)
}
