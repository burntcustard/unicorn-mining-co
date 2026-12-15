//! Choose the route and manifest once, before anyone accepts the contract.

use super::*;
use crate::objects::mission::{Convoy, ConvoyProgress, ConvoyStop};
use crate::protocol::MapMarker;

pub(super) fn weighted_index(weights: &[u32], random: &mut SeededRandom) -> usize {
    let mut roll = (random.next_float() * f64::from(weights.iter().sum::<u32>())) as u32;
    for (index, &weight) in weights.iter().enumerate() {
        if roll < weight {
            return index;
        }
        roll -= weight;
    }
    unreachable!("mission weights are positive");
}

impl Issuer {
    fn departure_gates(
        &self,
        map: &SectorMap,
        mut target: usize,
        mut route: Route,
    ) -> Vec<ConvoyStop> {
        let mut stops = Vec::with_capacity(route.jumps + 1);
        while let Some((source, position)) = route.via {
            stops.push(ConvoyStop {
                sector: map.sectors[source].id.clone(),
                station: None,
                name: map.sectors[target].name.clone(),
                position,
            });
            target = source;
            route = self
                .routes
                .iter()
                .find(|(index, _)| *index == source)
                .unwrap()
                .1;
        }
        stops.reverse();
        stops
    }

    pub(super) fn convoy(
        &self,
        map: &SectorMap,
        catalog: &Catalog,
        task: &Task,
        (target, trip): (usize, Route),
        markers: &[MapMarker],
        random: &mut SeededRandom,
    ) -> Option<(Vector, Objective)> {
        let sector = &map.sectors[target].id;
        let offset = sector_offset(target, sector, catalog);
        let destinations = markers
            .iter()
            .filter(|marker| marker.id + offset != self.id);
        let station = |marker: &MapMarker| ConvoyStop {
            sector: sector.clone(),
            station: Some(offset + marker.id),
            position: marker.position,
            name: catalog.station_specs[&marker.definition_id].name.clone(),
        };
        let (pilots, ship, gold) = match task {
            Task::Escort {
                pilots, ship, gold, ..
            }
            | Task::Ambush {
                pilots, ship, gold, ..
            } => (pilots, ship, *gold),
            _ => unreachable!(),
        };
        let mut convoy = Convoy {
            ambush: matches!(task, Task::Ambush { .. }),
            pilot: pilots[(random.next_float() * pilots.len() as f64) as usize].clone(),
            ship: ship.clone(),
            gold,
            ..Default::default()
        };
        let waypoint = match task {
            Task::Escort {
                raids,
                raiders,
                radius,
                ..
            } => {
                let destination = destinations
                    .min_by_key(|marker| marker.position.distance_squared(trip.arrival) as u64)?;
                convoy.route = self.departure_gates(map, target, trip);
                convoy.route.push(station(destination));
                convoy.radius = *radius;
                convoy.raids = count(raids, random);
                convoy.raiders = (0..convoy.raids).map(|_| count(raiders, random)).collect();
                convoy.state = ConvoyProgress {
                    leg_start: self.position,
                    total: trip.distance + trip.arrival.distance(destination.position),
                    ..Default::default()
                };
                destination.position
            }
            Task::Ambush {
                stations,
                guards,
                turrets,
                ..
            } => {
                let mut nearby: Vec<_> = destinations.collect();
                if nearby.len() < stations.min {
                    return None;
                }
                nearby.sort_by_key(|marker| marker.position.distance_squared(trip.arrival) as u64);
                nearby.truncate(count(stations, random));
                // Wind around the center so four or more stops don't produce
                // a crossing. Start on the side nearest the incoming pilot.
                let start = nearby[0].position;
                let center = nearby
                    .iter()
                    .fold(Vector::ZERO, |sum, marker| sum + marker.position)
                    * (1.0 / nearby.len() as f64);
                let angle = |v: Vector| (v.y - center.y).atan2(v.x - center.x);
                nearby.sort_by(|a, b| angle(a.position).total_cmp(&angle(b.position)));
                let first = nearby
                    .iter()
                    .position(|marker| marker.position == start)
                    .unwrap();
                nearby.rotate_left(first);
                convoy.route = nearby.into_iter().map(station).collect();
                convoy.guards = count(guards, random);
                convoy.turrets = count(turrets, random);
                start
            }
            _ => unreachable!(),
        };
        Some((waypoint, Objective::Convoy(Box::new(convoy))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambush_minimum_stops_excludes_the_issuer() {
        let catalog = Arc::new(Catalog::load().unwrap());
        let mut sectors = Sectors::new(25.0, catalog.clone()).unwrap();
        let index = sectors.start;
        let region = &mut sectors[index].regions;
        let offset = region.id_offset;
        let markers = region.procedural.map_stations().to_vec();
        let origin = markers[0].id + offset;
        let issuer = sectors.issuer(index, origin, &catalog, 0);
        let local = *issuer.routes.iter().find(|(i, _)| *i == index).unwrap();
        let (task, minimum) = catalog
            .mission_specs
            .iter()
            .find_map(|spec| match &spec.task {
                Task::Ambush { stations, .. } => Some((&spec.task, stations.min)),
                _ => None,
            })
            .unwrap();
        let generate = |markers: &[MapMarker]| {
            issuer.convoy(
                &sectors.map,
                &catalog,
                task,
                local,
                markers,
                &mut SeededRandom::new(25.0),
            )
        };
        assert!(generate(&markers[..minimum]).is_none());
        let (_, Objective::Convoy(plan)) = generate(&markers[..=minimum]).unwrap() else {
            unreachable!()
        };
        assert_eq!(plan.route.len(), minimum);
        assert!(plan.route.iter().all(|stop| stop.station != Some(origin)));
    }
}
