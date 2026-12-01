//! Groups of speakers, read from `ZoneGroupTopology` (ADR 0029). Jukelet does not group or ungroup speakers; it
//! sends transport commands for a speaker to the coordinator of its group, which plays for the whole group.

use crate::http::Failed;
use crate::speaker;
use crate::xml;

/// A speaker as the zone group state names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// The UDN without `uuid:`.
    pub udn: String,
    /// The UDN of the speaker that coordinates its group; its own if it plays alone.
    pub coordinator: String,
    /// Its address, from the location of its description.
    pub host: Option<String>,
    pub room: String,
    /// A speaker that plays only as a part of another, as the second of a stereo pair or a subwoofer does.
    pub invisible: bool,
}

/// The members of every group, from the text of `GetZoneGroupState`.
pub fn members(state: &str) -> Vec<Member> {
    let mut members = Vec::new();
    for group in xml::elements(state, "ZoneGroup") {
        let Some(coordinator) = group.attribute("Coordinator") else {
            continue;
        };
        for member in xml::elements(group.content, "ZoneGroupMember") {
            let Some(udn) = member.attribute("UUID") else {
                continue;
            };
            let host = (member.attribute("Location"))
                .and_then(|location| host_of(&location).map(str::to_owned));
            members.push(Member {
                udn,
                coordinator: coordinator.clone(),
                host,
                room: member.attribute("ZoneName").unwrap_or_default(),
                invisible: member.attribute("Invisible").as_deref() == Some("1"),
            });
        }
    }
    members
}

/// Asks a speaker for the groups of the household it belongs to.
pub fn read(host: &str) -> Result<Vec<Member>, Failed> {
    let state = speaker::zone_group_state(host)?;
    Ok(members(&state))
}

/// The host of an address as `http://192.168.1.20:1400/xml/device_description.xml`.
fn host_of(location: &str) -> Option<&str> {
    let rest = location.strip_prefix("http://")?;
    let authority = rest.split('/').next()?;
    Some(
        authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_name_their_coordinator_and_members() {
        let state = r#"<ZoneGroupState><ZoneGroups>
            <ZoneGroup Coordinator="RINCON_A01400" ID="RINCON_A01400:1">
              <ZoneGroupMember UUID="RINCON_A01400" Location="http://192.168.1.20:1400/xml/device_description.xml" ZoneName="Salon"/>
              <ZoneGroupMember UUID="RINCON_B01400" Location="http://192.168.1.21:1400/xml/device_description.xml" ZoneName="Kuchnia"/>
            </ZoneGroup>
            <ZoneGroup Coordinator="RINCON_C01400" ID="RINCON_C01400:7">
              <ZoneGroupMember UUID="RINCON_C01400" Location="http://192.168.1.22:1400/xml/device_description.xml" ZoneName="Pokój Mii">
                <Satellite UUID="RINCON_D01400" Location="http://192.168.1.23:1400/xml/device_description.xml" ZoneName="Pokój Mii" Invisible="1"/>
              </ZoneGroupMember>
              <ZoneGroupMember UUID="RINCON_E01400" Location="http://192.168.1.24:1400/xml/device_description.xml" ZoneName="Pokój Mii" Invisible="1"/>
            </ZoneGroup>
          </ZoneGroups></ZoneGroupState>"#;
        let members = members(state);
        let described: Vec<(&str, &str, Option<&str>, bool)> = members
            .iter()
            .map(|member| {
                (
                    member.udn.as_str(),
                    member.coordinator.as_str(),
                    member.host.as_deref(),
                    member.invisible,
                )
            })
            .collect();
        assert_eq!(
            described,
            [
                (
                    "RINCON_A01400",
                    "RINCON_A01400",
                    Some("192.168.1.20"),
                    false
                ),
                (
                    "RINCON_B01400",
                    "RINCON_A01400",
                    Some("192.168.1.21"),
                    false
                ),
                (
                    "RINCON_C01400",
                    "RINCON_C01400",
                    Some("192.168.1.22"),
                    false
                ),
                ("RINCON_E01400", "RINCON_C01400", Some("192.168.1.24"), true),
            ]
        );
        assert_eq!(members[2].room, "Pokój Mii");
    }
}
