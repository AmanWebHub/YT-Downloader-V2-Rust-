//! MPEG-DASH (ISO/IEC 23009-1) manifest parsing for on-demand (static) presentations.

use super::hls::resolve;
use super::manifest::*;
use roxmltree::{Document, Node, ParsingOptions};

pub fn parse(text: &str, url: &str) -> Result<StreamManifest, StreamError> {
    // DTDs are refused (no entity expansion tricks).
    let document = Document::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: false,
            ..Default::default()
        },
    )
    .map_err(|error| StreamError::Invalid(format!("the MPD is not valid XML ({error})")))?;
    let root = document.root_element();
    if root.tag_name().name() != "MPD" {
        return Err(StreamError::Invalid(
            "the document is not an MPD manifest".to_owned(),
        ));
    }
    let live = root
        .attribute("type")
        .is_some_and(|value| value.eq_ignore_ascii_case("dynamic"));
    let total_duration = root
        .attribute("mediaPresentationDuration")
        .and_then(parse_iso_duration);

    let periods: Vec<Node> = children(root, "Period").collect();
    if periods.is_empty() {
        return Err(StreamError::Invalid("the MPD has no Period".to_owned()));
    }
    if periods.len() > 1 {
        return Err(StreamError::Unsupported(
            "this DASH manifest has several periods (often advertising or chapters)".to_owned(),
        ));
    }
    let period = periods[0];
    let period_duration = period
        .attribute("duration")
        .and_then(parse_iso_duration)
        .or(total_duration)
        .unwrap_or(0.0);

    let mut base = url.to_owned();
    for node in [root, period] {
        if let Some(text) = child_text(node, "BaseURL") {
            base = resolve(&base, &text)?;
        }
    }

    let mut manifest = StreamManifest {
        kind: ManifestKind::Dash,
        url: url.to_owned(),
        video: Vec::new(),
        audio: Vec::new(),
        subtitles: Vec::new(),
        live,
        drm_systems: Vec::new(),
        direct_plan: None,
    };

    for set in children(period, "AdaptationSet") {
        let set_protection = protection_systems(set);
        let mut set_base = base.clone();
        if let Some(text) = child_text(set, "BaseURL") {
            set_base = resolve(&set_base, &text)?;
        }
        for representation in children(set, "Representation") {
            let mut rep_base = set_base.clone();
            if let Some(text) = child_text(representation, "BaseURL") {
                rep_base = resolve(&set_base, &text)?;
            }
            let attr = |name: &str| {
                representation
                    .attribute(name)
                    .or_else(|| set.attribute(name))
            };
            let mime = attr("mimeType").unwrap_or("").to_ascii_lowercase();
            let codecs = attr("codecs").unwrap_or("").to_owned();
            let content_type = set
                .attribute("contentType")
                .map(str::to_ascii_lowercase)
                .unwrap_or_else(|| {
                    if mime.starts_with("video") {
                        "video".to_owned()
                    } else if mime.starts_with("audio") {
                        "audio".to_owned()
                    } else if mime.starts_with("text") || mime.contains("ttml") {
                        "text".to_owned()
                    } else if attr("width").is_some() {
                        "video".to_owned()
                    } else {
                        String::new()
                    }
                });
            let mut systems = set_protection.clone();
            for system in protection_systems(representation) {
                if !systems.contains(&system) {
                    systems.push(system);
                }
            }
            for system in &systems {
                if !manifest.drm_systems.contains(system) {
                    manifest.drm_systems.push(system.clone());
                }
            }
            let protected = !systems.is_empty();
            let id = representation.attribute("id").unwrap_or("0").to_owned();
            let bandwidth: u64 = attr("bandwidth")
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);

            if content_type == "text" {
                manifest.subtitles.push(SubtitleTrack {
                    id: format!("dash-sub-{id}"),
                    language: set.attribute("lang").map(str::to_owned),
                    name: set.attribute("lang").unwrap_or("subtitles").to_owned(),
                    url: child_text(representation, "BaseURL").map(|_| rep_base.clone()),
                });
                continue;
            }
            if content_type != "video" && content_type != "audio" {
                continue;
            }
            let plan = build_plan(
                representation,
                set,
                period,
                &rep_base,
                &id,
                bandwidth,
                period_duration,
            )?;
            if content_type == "video" {
                manifest.video.push(VideoTrack {
                    id: format!("dash-video-{id}"),
                    width: attr("width")
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0),
                    height: attr("height")
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0),
                    bandwidth,
                    codecs,
                    frame_rate: attr("frameRate").and_then(parse_frame_rate),
                    audio_group: None,
                    audio_only: false,
                    protected,
                    source: TrackSource::Planned(plan),
                });
            } else {
                let channels = children(representation, "AudioChannelConfiguration")
                    .chain(children(set, "AudioChannelConfiguration"))
                    .next()
                    .and_then(|node| node.attribute("value"))
                    .map(str::to_owned);
                manifest.audio.push(AudioTrack {
                    id: format!("dash-audio-{id}"),
                    group: None,
                    language: set.attribute("lang").map(str::to_owned),
                    name: child_text(set, "Label")
                        .unwrap_or_else(|| set.attribute("lang").unwrap_or("audio").to_owned()),
                    codecs,
                    bandwidth,
                    channels,
                    is_default: children(set, "Role")
                        .any(|role| role.attribute("value") == Some("main")),
                    protected,
                    source: Some(TrackSource::Planned(plan)),
                });
            }
        }
    }
    if manifest.video.is_empty() && manifest.audio.is_empty() {
        return Err(StreamError::Invalid(
            "the MPD lists no audio or video representations".to_owned(),
        ));
    }
    Ok(manifest)
}

fn children<'a, 'b: 'a>(
    node: Node<'a, 'b>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

fn child_text(node: Node, name: &'static str) -> Option<String> {
    children(node, name)
        .next()
        .and_then(|child| child.text())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Names of the DRM systems / encryption schemes declared by `ContentProtection` children.
fn protection_systems(node: Node) -> Vec<String> {
    let mut out = Vec::new();
    for protection in children(node, "ContentProtection") {
        let scheme = protection
            .attribute("schemeIdUri")
            .unwrap_or("")
            .to_ascii_lowercase();
        let name = if scheme.contains("edef8ba9") {
            "Widevine"
        } else if scheme.contains("9a04f079") {
            "PlayReady"
        } else if scheme.contains("94ce86fb") {
            "FairPlay"
        } else if scheme.contains("mp4protection") {
            "CENC common encryption"
        } else {
            "content protection"
        };
        if !out.iter().any(|existing: &String| existing == name) {
            out.push(name.to_owned());
        }
    }
    out
}

fn parse_frame_rate(value: &str) -> Option<f64> {
    match value.split_once('/') {
        Some((numerator, denominator)) => {
            let denominator: f64 = denominator.trim().parse().ok()?;
            (denominator > 0.0).then(|| {
                numerator
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .map(|n| n / denominator)
            })?
        }
        None => value.trim().parse().ok(),
    }
}

/// ISO 8601 duration such as `PT1H2M3.5S` → seconds.
pub fn parse_iso_duration(value: &str) -> Option<f64> {
    let rest = value.trim().strip_prefix('P')?;
    let (date, time) = match rest.split_once('T') {
        Some((date, time)) => (date, time),
        None => (rest, ""),
    };
    let mut seconds = 0.0;
    let mut number = String::new();
    for ch in date.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            number.push(ch);
        } else {
            let value: f64 = number.parse().ok()?;
            number.clear();
            seconds += match ch {
                'Y' => value * 365.0 * 86400.0,
                'M' => value * 30.0 * 86400.0,
                'W' => value * 7.0 * 86400.0,
                'D' => value * 86400.0,
                _ => return None,
            };
        }
    }
    for ch in time.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            number.push(ch);
        } else {
            let value: f64 = number.parse().ok()?;
            number.clear();
            seconds += match ch {
                'H' => value * 3600.0,
                'M' => value * 60.0,
                'S' => value,
                _ => return None,
            };
        }
    }
    Some(seconds)
}

/// Expands `$RepresentationID$`, `$Number$`, `$Bandwidth$`, `$Time$` (with optional `%0Nd`) and `$$`.
pub fn expand_template(template: &str, id: &str, bandwidth: u64, number: u64, time: u64) -> String {
    let mut out = String::new();
    let mut parts = template.split('$');
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    let mut inside = true;
    let mut rest: Vec<&str> = parts.collect();
    rest.reverse();
    while let Some(part) = rest.pop() {
        if inside {
            let (name, format) = match part.split_once('%') {
                Some((name, format)) => (name, Some(format)),
                None => (part, None),
            };
            let render = |value: u64| match format {
                Some(spec) => {
                    let width: usize = spec
                        .trim_start_matches('0')
                        .trim_end_matches('d')
                        .parse()
                        .unwrap_or(0);
                    format!("{value:0width$}")
                }
                None => value.to_string(),
            };
            match name {
                "" => out.push('$'),
                "RepresentationID" => out.push_str(id),
                "Number" => out.push_str(&render(number)),
                "Bandwidth" => out.push_str(&render(bandwidth)),
                "Time" => out.push_str(&render(time)),
                other => {
                    out.push('$');
                    out.push_str(other);
                    out.push('$');
                }
            }
        } else {
            out.push_str(part);
        }
        inside = !inside;
    }
    out
}

fn find_in_scope<'a, 'b: 'a>(
    representation: Node<'a, 'b>,
    set: Node<'a, 'b>,
    period: Node<'a, 'b>,
    name: &'static str,
) -> Option<Node<'a, 'b>> {
    children(representation, name)
        .next()
        .or_else(|| children(set, name).next())
        .or_else(|| children(period, name).next())
}

fn build_plan(
    representation: Node,
    set: Node,
    period: Node,
    base: &str,
    id: &str,
    bandwidth: u64,
    period_duration: f64,
) -> Result<SegmentPlan, StreamError> {
    let mut plan = SegmentPlan {
        duration: period_duration,
        ..SegmentPlan::default()
    };

    if let Some(template) = find_in_scope(representation, set, period, "SegmentTemplate") {
        let timescale: f64 = template
            .attribute("timescale")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0_f64)
            .max(1.0);
        let media = template.attribute("media").ok_or_else(|| {
            StreamError::Invalid("SegmentTemplate without a media attribute".to_owned())
        })?;
        if let Some(init) = template.attribute("initialization") {
            plan.init = Some(SegmentRef {
                url: resolve(base, &expand_template(init, id, bandwidth, 0, 0))?,
                range: None,
                duration: 0.0,
                sequence: 0,
                key: None,
            });
        }
        let start_number: u64 = template
            .attribute("startNumber")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        let mut entries: Vec<(u64, f64)> = Vec::new(); // (time, seconds)
        if let Some(timeline) = children(template, "SegmentTimeline").next() {
            let mut time: u64 = 0;
            for entry in children(timeline, "S") {
                if let Some(start) = entry.attribute("t").and_then(|v| v.parse().ok()) {
                    time = start;
                }
                let duration: u64 = entry
                    .attribute("d")
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| {
                        StreamError::Invalid("a SegmentTimeline entry has no duration".to_owned())
                    })?;
                let mut repeat: i64 = entry
                    .attribute("r")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                if repeat < 0 {
                    // Repeats until the end of the period.
                    let remaining = (period_duration * timescale) as i64 - time as i64;
                    repeat = (remaining / duration.max(1) as i64 - 1).max(0);
                }
                for _ in 0..=repeat {
                    entries.push((time, duration as f64 / timescale));
                    time += duration;
                }
                if entries.len() > 500_000 {
                    return Err(StreamError::Invalid(
                        "the SegmentTimeline is unreasonably long".to_owned(),
                    ));
                }
            }
        } else {
            let duration: f64 = template
                .attribute("duration")
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| {
                    StreamError::Invalid(
                        "SegmentTemplate has neither a timeline nor a duration".to_owned(),
                    )
                })?;
            if duration <= 0.0 || period_duration <= 0.0 {
                return Err(StreamError::Invalid(
                    "cannot work out the number of segments (no presentation duration)".to_owned(),
                ));
            }
            let seconds = duration / timescale;
            let count = (period_duration / seconds).ceil() as u64;
            if count > 500_000 {
                return Err(StreamError::Invalid(
                    "the manifest lists an unreasonable number of segments".to_owned(),
                ));
            }
            for index in 0..count {
                entries.push(((index as f64 * duration) as u64, seconds));
            }
        }
        for (index, (time, seconds)) in entries.into_iter().enumerate() {
            let number = start_number + index as u64;
            plan.segments.push(SegmentRef {
                url: resolve(base, &expand_template(media, id, bandwidth, number, time))?,
                range: None,
                duration: seconds,
                sequence: number,
                key: None,
            });
        }
    } else if let Some(list) = find_in_scope(representation, set, period, "SegmentList") {
        if let Some(init) = children(list, "Initialization").next() {
            if let Some(source) = init.attribute("sourceURL") {
                plan.init = Some(SegmentRef {
                    url: resolve(base, source)?,
                    range: None,
                    duration: 0.0,
                    sequence: 0,
                    key: None,
                });
            }
        }
        let timescale: f64 = list
            .attribute("timescale")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0_f64)
            .max(1.0);
        let seconds = list
            .attribute("duration")
            .and_then(|v| v.parse::<f64>().ok())
            .map_or(0.0, |d| d / timescale);
        for (index, entry) in children(list, "SegmentURL").enumerate() {
            let media = entry.attribute("media").ok_or_else(|| {
                StreamError::Invalid("a SegmentURL has no media attribute".to_owned())
            })?;
            let range = entry.attribute("mediaRange").and_then(|value| {
                let (from, to) = value.split_once('-')?;
                let (from, to): (u64, u64) = (from.parse().ok()?, to.parse().ok()?);
                Some((from, to.checked_sub(from)? + 1))
            });
            plan.segments.push(SegmentRef {
                url: resolve(base, media)?,
                range,
                duration: seconds,
                sequence: index as u64,
                key: None,
            });
        }
    } else {
        // A single file described by BaseURL (progressive MP4/WebM inside a DASH wrapper).
        plan.segments.push(SegmentRef {
            url: base.to_owned(),
            range: None,
            duration: period_duration,
            sequence: 0,
            key: None,
        });
    }
    if plan.segments.is_empty() {
        return Err(StreamError::Invalid(
            "a representation lists no segments".to_owned(),
        ));
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MPD: &str = r#"<?xml version="1.0"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT10S">
 <BaseURL>https://cdn.example/dash/</BaseURL>
 <Period>
  <AdaptationSet contentType="video" mimeType="video/mp4" segmentAlignment="true">
   <SegmentTemplate timescale="1000" initialization="v-$RepresentationID$-init.mp4" media="v-$RepresentationID$-$Number%05d$.m4s" duration="4000" startNumber="1"/>
   <Representation id="v360" bandwidth="800000" width="640" height="360" codecs="avc1.4d401e" frameRate="30000/1001"/>
   <Representation id="v720" bandwidth="2800000" width="1280" height="720" codecs="avc1.4d401f" frameRate="25"/>
  </AdaptationSet>
  <AdaptationSet contentType="audio" mimeType="audio/mp4" lang="en">
   <Role schemeIdUri="urn:mpeg:dash:role:2011" value="main"/>
   <AudioChannelConfiguration schemeIdUri="x" value="2"/>
   <SegmentTemplate timescale="48000" initialization="a-init.mp4" media="a-$Time$.m4s">
    <SegmentTimeline><S t="0" d="192000" r="1"/><S d="96000"/></SegmentTimeline>
   </SegmentTemplate>
   <Representation id="a1" bandwidth="128000" codecs="mp4a.40.2"/>
  </AdaptationSet>
  <AdaptationSet contentType="text" lang="en"><Representation id="s1" mimeType="text/vtt"><BaseURL>subs.vtt</BaseURL></Representation></AdaptationSet>
 </Period>
</MPD>"#;

    #[test]
    fn parses_representations_and_segments() {
        let manifest = parse(MPD, "https://host.example/manifest.mpd").unwrap();
        assert_eq!(manifest.video.len(), 2);
        assert_eq!(manifest.video[1].height, 720);
        assert!((manifest.video[0].frame_rate.unwrap() - 29.97).abs() < 0.01);
        assert_eq!(manifest.audio.len(), 1);
        assert_eq!(manifest.audio[0].language.as_deref(), Some("en"));
        assert!(manifest.audio[0].is_default);
        assert_eq!(manifest.audio[0].channels.as_deref(), Some("2"));
        assert_eq!(manifest.subtitles.len(), 1);
        let TrackSource::Planned(video) = &manifest.video[0].source else {
            panic!("planned")
        };
        assert_eq!(video.segments.len(), 3); // ceil(10/4)
        assert_eq!(
            video.init.as_ref().unwrap().url,
            "https://cdn.example/dash/v-v360-init.mp4"
        );
        assert_eq!(
            video.segments[2].url,
            "https://cdn.example/dash/v-v360-00003.m4s"
        );
        let Some(TrackSource::Planned(audio)) = &manifest.audio[0].source else {
            panic!("planned")
        };
        assert_eq!(audio.segments.len(), 3);
        assert_eq!(
            audio.segments[1].url,
            "https://cdn.example/dash/a-192000.m4s"
        );
        assert_eq!(
            audio.segments[2].url,
            "https://cdn.example/dash/a-384000.m4s"
        );
    }

    #[test]
    fn drm_is_detected_per_track() {
        let mpd = r#"<MPD type="static" mediaPresentationDuration="PT4S"><Period>
<AdaptationSet contentType="video" mimeType="video/mp4">
<ContentProtection schemeIdUri="urn:uuid:EDEF8BA9-79D6-4ACE-A3C8-27DCD51D21ED"/>
<Representation id="1" bandwidth="1" width="10" height="10"><BaseURL>a.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#;
        let manifest = parse(mpd, "https://h.example/m.mpd").unwrap();
        assert!(manifest.video[0].protected);
        assert_eq!(manifest.drm_systems, vec!["Widevine".to_owned()]);
    }

    #[test]
    fn rejects_live_multi_period_and_bad_xml() {
        assert!(matches!(
            parse("<MPD", "https://h.example/m.mpd"),
            Err(StreamError::Invalid(_))
        ));
        let multi = r#"<MPD type="static"><Period/><Period/></MPD>"#;
        assert!(matches!(
            parse(multi, "https://h.example/m.mpd"),
            Err(StreamError::Unsupported(_))
        ));
        let dtd = "<!DOCTYPE MPD [<!ENTITY a \"b\">]><MPD/>";
        assert!(parse(dtd, "https://h.example/m.mpd").is_err());
        let live = r#"<MPD type="dynamic" mediaPresentationDuration="PT4S"><Period><AdaptationSet contentType="video"><Representation id="1" bandwidth="1" width="1" height="1"><BaseURL>a.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#;
        assert!(parse(live, "https://h.example/m.mpd").unwrap().live);
    }

    #[test]
    fn durations_and_templates() {
        assert_eq!(parse_iso_duration("PT1H2M3.5S"), Some(3723.5));
        assert_eq!(parse_iso_duration("PT0S"), Some(0.0));
        assert_eq!(parse_iso_duration("nonsense"), None);
        assert_eq!(
            expand_template(
                "a/$RepresentationID$/$Number%03d$-$Bandwidth$.m4s",
                "x",
                99,
                7,
                0
            ),
            "a/x/007-99.m4s"
        );
        assert_eq!(
            expand_template("cost$$5/$Time$", "x", 1, 1, 42),
            "cost$5/42"
        );
    }
}
