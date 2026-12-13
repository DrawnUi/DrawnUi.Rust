#![cfg_attr(not(target_os = "emscripten"), allow(dead_code))]
//! The page's time zone as a POSIX `TZ` rule for code that reads `TZ` (chrono's `Local`): there is
//! no time zone database in the browser build, so without it local time is UTC. The rule is made
//! from the offsets and switch days the page's `Date` gives for this year (as .NET's
//! `DateTime.Now`, local time in the browser).

/// A switch between standard and daylight time, in the local wall time just before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Switch {
    /// 1 to 12.
    pub month: u32,
    /// Day of the month, 1 to 31.
    pub day: u32,
    /// 0 = Sunday.
    pub weekday: u32,
    pub days_in_month: u32,
    /// Minutes after local midnight, wall time before the switch.
    pub minutes: u32,
    /// Offset east of UTC before and after, minutes.
    pub before: i32,
    pub after: i32,
}

/// The POSIX rule for offsets `january` and `july` (minutes east of UTC) and the year's switches:
/// a fixed offset when there are no two switches, else standard + daylight time with the switch
/// days as "month.week.weekday" (week 5 = the last one of the month).
pub(crate) fn posix_tz(january: i32, july: i32, switches: &[Switch]) -> String {
    let (standard, daylight) = (january.min(july), january.max(july));
    let start = switches.iter().find(|s| s.before == standard && s.after == daylight);
    let end = switches.iter().find(|s| s.before == daylight && s.after == standard);
    match (start, end) {
        (Some(start), Some(end)) if standard != daylight => format!(
            "{}{}{}{},{},{}",
            name(standard),
            offset(standard),
            name(daylight),
            offset(daylight),
            when(start),
            when(end)
        ),
        _ => format!("{}{}", name(january), offset(january)),
    }
}

/// `<+0130>`: a quoted name made from the offset (no abbreviation is known).
fn name(east: i32) -> String {
    let a = east.unsigned_abs();
    format!("<{}{:02}{:02}>", if east < 0 { '-' } else { '+' }, a / 60, a % 60)
}

/// POSIX counts west of UTC: east +90 minutes is "-1:30".
fn offset(east: i32) -> String {
    let a = east.unsigned_abs();
    let sign = if east > 0 { "-" } else { "" };
    if a % 60 == 0 { format!("{sign}{}", a / 60) } else { format!("{sign}{}:{:02}", a / 60, a % 60) }
}

fn when(s: &Switch) -> String {
    let week = if s.day + 7 > s.days_in_month { 5 } else { s.day.div_ceil(7) };
    let time = if s.minutes % 60 == 0 { format!("{}", s.minutes / 60) } else { format!("{}:{:02}", s.minutes / 60, s.minutes % 60) };
    format!("M{}.{}.{}/{}", s.month, week, s.weekday, time)
}

/// Asks the page for this year's offsets and switches and sets `TZ` (browser only). The answer is
/// "january july" then one "month day weekday days minutes before after" per switch, ";" between.
#[cfg(target_os = "emscripten")]
pub(crate) fn set_from_page() {
    unsafe extern "C" {
        fn emscripten_run_script_string(script: *const std::ffi::c_char) -> *const std::ffi::c_char;
    }
    const PROBE: &std::ffi::CStr = c"(()=>{var y=new Date().getFullYear(),o=t=>-new Date(t).getTimezoneOffset(),a=Date.UTC(y,0,1),b=Date.UTC(y+1,0,1),D=864e5,r=[o(Date.UTC(y,0,1))+' '+o(Date.UTC(y,6,1))];for(var t=a;t<b;t+=D){if(o(t)==o(t+D))continue;var l=t,h=t+D;while(h-l>6e4){var m=Math.floor((l+h)/2);if(o(m)==o(t))l=m;else h=m}var p=o(l),w=new Date(h+p*6e4),dim=new Date(Date.UTC(w.getUTCFullYear(),w.getUTCMonth()+1,0)).getUTCDate();r.push([w.getUTCMonth()+1,w.getUTCDate(),w.getUTCDay(),dim,w.getUTCHours()*60+w.getUTCMinutes(),p,o(h)].join(' '))}return r.join(';')})()";
    let answer = unsafe { std::ffi::CStr::from_ptr(emscripten_run_script_string(PROBE.as_ptr())) }.to_string_lossy().into_owned();
    if let Some(rule) = parse(&answer) {
        // SAFETY: at startup, before the app runs; the browser build has one thread here.
        unsafe { std::env::set_var("TZ", rule) };
    }
}

/// The rule for the page's answer (see `set_from_page`).
pub(crate) fn parse(answer: &str) -> Option<String> {
    let mut parts = answer.split(';');
    let mut first = parts.next()?.split(' ').map(|n| n.parse::<i32>());
    let (january, july) = (first.next()?.ok()?, first.next()?.ok()?);
    let mut switches = Vec::new();
    for part in parts {
        let n: Vec<i32> = part.split(' ').map(|n| n.parse()).collect::<Result<_, _>>().ok()?;
        let [month, day, weekday, days_in_month, minutes, before, after] = n[..] else { return None };
        let u = |v: i32| v as u32;
        switches.push(Switch { month: u(month), day: u(day), weekday: u(weekday), days_in_month: u(days_in_month), minutes: u(minutes), before, after });
    }
    Some(posix_tz(january, july, &switches))
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn the_page_answer_becomes_a_posix_rule() {
        // Europe/Paris 2026: 29 March 02:00 CET to CEST, 25 October 03:00 CEST to CET.
        assert_eq!(parse("60 120;3 29 0 31 120 60 120;10 25 0 31 180 120 60").unwrap(), "<+0100>-1<+0200>-2,M3.5.0/2,M10.5.0/3");
        // America/New_York 2026: 8 March 02:00, 1 November 02:00.
        assert_eq!(parse("-300 -240;3 8 0 31 120 -300 -240;11 1 0 30 120 -240 -300").unwrap(), "<-0500>5<-0400>4,M3.2.0/2,M11.1.0/2");
        // Australia/Sydney: daylight time in January, the year starts in it.
        assert_eq!(parse("660 600;4 5 0 30 180 660 600;10 4 0 31 120 600 660").unwrap(), "<+1000>-10<+1100>-11,M10.1.0/2,M4.1.0/3");
        // America/St_Johns (half an hour) and Pacific/Chatham (three quarters), as the page gives them.
        assert_eq!(parse("-210 -150;3 8 0 31 120 -210 -150;11 1 0 30 120 -150 -210").unwrap(), "<-0330>3:30<-0230>2:30,M3.2.0/2,M11.1.0/2");
        assert_eq!(parse("825 765;4 5 0 30 225 825 765;9 27 0 30 165 765 825").unwrap(), "<+1245>-12:45<+1345>-13:45,M9.5.0/2:45,M4.1.0/3:45");
        // Three switches a year (Africa/Casablanca's Ramadan): the January offset all year.
        assert_eq!(parse("60 60;2 15 0 28 180 60 0;3 22 0 31 120 0 60;9 20 0 30 120 60 0").unwrap(), "<+0100>-1");
        // Asia/Kolkata: no daylight time, half an hour.
        assert_eq!(parse("330 330").unwrap(), "<+0530>-5:30");
        assert_eq!(parse("0 0").unwrap(), "<+0000>0");
        assert_eq!(parse("garbage"), None);
    }
}
