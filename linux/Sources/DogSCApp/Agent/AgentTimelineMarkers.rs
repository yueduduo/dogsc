//! The MCP protocol addresses visible occurrences in output seconds. Retries
//! return the same anchor without creating another undo point or revision.
use super::*;

fn row(p: &Project, m: &Marker, limit: f64) -> Value {
    let segment = p.locate(m.time).0;
    json!({"id":m.id.to_string().to_uppercase(),"number":m.number,
        "segmentID":format!("main-{segment}"), "name":m.label(),
        "hasNote":!m.name.trim().is_empty() && m.name!=format!("标记 {}",m.number),
        "type":if m.duration.is_some(){"range"}else{"point"},
        "start":m.time,"end":m.end(limit)})
}

pub(super) fn rows(p: &Project) -> Vec<Value> {
    let limit = p.duration();
    let mut visible: Vec<_> = p.markers.iter().collect();
    visible.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.number.cmp(&b.number)));
    visible.into_iter().map(|m| row(p, m, limit)).collect()
}

pub(super) fn add(
    p: &mut Project,
    start: f64,
    end: Option<f64>,
    name: Option<String>,
) -> Result<(usize, bool)> {
    let limit = p.duration();
    if !(0.0..limit).contains(&start) {
        return Err("标记起点必须位于主轨可见片段内".into());
    }
    if end.is_some_and(|t| !t.is_finite() || t <= start || t > limit) {
        return Err("范围标记终点必须晚于起点且不超出成片".into());
    }
    let name = name
        .unwrap_or_default()
        .lines()
        .collect::<Vec<_>>()
        .join(" ");
    if name.contains('\0') {
        return Err("标记含无效字符".into());
    }
    let segment = p.locate(start).0;
    let tolerance = 0.5 / p.sources[p.segments[segment].source].fps.max(1.) + 1e-6;
    if let Some((i, m)) = p
        .markers
        .iter()
        .enumerate()
        .find(|(_, m)| (m.time - start).abs() <= tolerance && p.locate(m.time).0 == segment)
    {
        if m.name == name.trim()
            && m.duration.is_some() == end.is_some()
            && (m.end(limit) - end.unwrap_or(start)).abs() < 1e-6
        {
            return Ok((i, false));
        }
        return Err("同一帧已有不同的标记，请先用 timeline_get 检查。原标记已保留。".into());
    }
    let m = p.new_marker(start, end.map(|t| t - start), name);
    Ok((p.put_marker(m), true))
}

pub(super) fn response(p: &Project, i: usize, added: bool) -> Value {
    let m = &p.markers[i];
    let limit = p.duration();
    let occurrences: Vec<_> = p
        .markers
        .iter()
        .filter(|item| item.id == m.id)
        .map(|item| row(p, item, limit))
        .collect();
    json!({"marker":row(p,m,limit),"occurrences":occurrences,"added":added})
}
