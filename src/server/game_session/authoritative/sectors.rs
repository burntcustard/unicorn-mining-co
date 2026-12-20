use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::ops::{Index, IndexMut};
use std::sync::Arc;
use std::time::Instant;

use crate::game_session::sector_transit::{
    GateNotice, PortalEffects, PortalEndpoint, PortalPlayer, PortalTraffic, SectorArrival,
    TransitAction, advance_gate_access, arrival_text, build_sector_portals, connect_portals,
    eligible_gate_access, gate_chat, portal, portal_mut, request_destination_opening,
    transfer_player,
};
use crate::game_session::world_checkpoint::WorldCheckpoint;
use crate::npc::sector::{Bounty, NpcPlayer, NpcWorld, SectorNpcs, convoy::Order};
use crate::objects::mission::Mission;
use crate::protocol::{GalacticMap, GalacticMapSector, ServerControl};
use crate::replication::ReplicationView;
use crate::replication::snapshot_writer::SnapshotBatch;
use crate::simulation::region_manager::ColdRegionBudget;
use crate::simulation::running_world::RunningWorld;
use crate::simulation::sector_generation::{Sector, SectorLink, SectorMap, generate_sector_map};
use crate::simulation::streaming::StreamingRegions;
use crate::simulation::world::{Entity, EntityKind, World};
use crate::specs::Catalog;
#[cfg(feature = "benchmark-fixtures")]
use crate::specs::Simulation;
use crate::utilities::seeded_random::SeededRandom;

use super::{
    Account, AuthoritativeSession, Input, ObserverSelection, SnapshotWriter, send_control,
};

pub(super) struct SectorRuntime {
    pub(super) running: RunningWorld,
    pub(super) regions: StreamingRegions<Entity>,
    pub(super) sector: Sector,
    pub(super) view: ReplicationView,
    pub(super) batch: SnapshotBatch,
    replication_ready: bool,
    pub(super) positions: Vec<super::Vector>,
    pub(super) last_sync: Option<u64>,
    pub(super) checkpoint: WorldCheckpoint,
    pub(super) npcs: SectorNpcs,
    #[cfg(feature = "benchmark-fixtures")]
    pub(super) miner_watch: Option<(i64, Simulation)>,
    pub(super) pirate_cooldowns: BTreeMap<String, u64>,
    pub(super) offer_round: u64,
    pub(super) station_offers: HashMap<i64, Vec<Mission>>,
    pub(super) retired_offers: BTreeSet<String>,
    traffic: PortalTraffic,
    effects: PortalEffects,
}

impl SectorRuntime {
    fn new(sector: Sector, sectors: &Sectors, now: Instant, tick: u64) -> io::Result<Self> {
        let map = &sectors.map;
        let catalog = &sectors.catalog;
        let portals = build_sector_portals(map, &sector.id, catalog)
            .ok_or_else(|| io::Error::other("invalid sector connections"))?;
        let mut running = RunningWorld::new(f64::from(sector.seed), Arc::clone(catalog));
        running.world.tick = tick;
        running.world.ids.next_entity = sectors.next_entity_id;
        running.world.ids.last_object = -portals.id_offset;
        if sectors.store_changes {
            running.world.save_changes();
        }
        let mut regions = StreamingRegions::new(sectors.seed as u32, catalog, Some(&sector));
        regions
            .procedural
            .share_cold_budget(Arc::clone(&sectors.region_budget));
        regions.id_offset = portals.id_offset;
        regions.gate_sites = portals.gate_sites;
        for portal in portals.portals {
            running
                .world
                .add_entity(EntityKind::Portal(Box::new(portal)), false);
        }
        Ok(Self {
            running,
            regions,
            sector,
            view: ReplicationView::default(),
            batch: SnapshotBatch::default(),
            replication_ready: false,
            positions: Vec::new(),
            last_sync: None,
            checkpoint: WorldCheckpoint::new(now),
            npcs: SectorNpcs::new(tick, catalog),
            #[cfg(feature = "benchmark-fixtures")]
            miner_watch: None,
            pirate_cooldowns: BTreeMap::new(),
            offer_round: 0,
            station_offers: HashMap::new(),
            retired_offers: BTreeSet::new(),
            traffic: PortalTraffic::default(),
            effects: PortalEffects::default(),
        })
    }

    pub(super) fn begin_replication(&mut self) {
        self.replication_ready = false;
    }

    pub(super) fn prepare_replication(&mut self) {
        if !self.replication_ready {
            self.running.world.replication_view(&mut self.view);
            self.batch.begin();
            self.replication_ready = true;
        }
    }
}

/// The sector map fixes iteration order. A destination is instantiated the
/// first time a gate connects, a ship arrives, or storage restores it.
pub(super) struct Sectors {
    pub(super) start: usize,
    pub(super) tick: u64,
    pub(super) next_entity_id: i64,
    seed: f64,
    store_changes: bool,
    catalog: Arc<Catalog>,
    pub(super) map: SectorMap,
    pub(super) runtimes: Vec<Option<SectorRuntime>>,
    region_budget: Arc<ColdRegionBudget>,
}

impl Sectors {
    pub(super) fn new(seed: f64, catalog: Arc<Catalog>) -> io::Result<Self> {
        let map = generate_sector_map(seed as u32, &catalog).map_err(io::Error::other)?;
        let start = map
            .sector_index(&catalog.starting_sector_id)
            .ok_or_else(|| io::Error::other("missing starting sector"))?;
        let mut sectors = Self {
            start,
            tick: 0,
            next_entity_id: 1 << 48,
            seed,
            store_changes: false,
            catalog,
            runtimes: std::iter::repeat_with(|| None)
                .take(map.sectors.len())
                .collect(),
            region_budget: Arc::default(),
            map,
        };
        sectors.load(start, Instant::now(), 0)?;
        Ok(sectors)
    }

    pub(super) fn enable_storage(&mut self) {
        self.store_changes = true;
        for sector in self.active_mut() {
            sector.running.world.save_changes();
        }
    }

    pub(super) fn index_of(&self, id: &str) -> Option<usize> {
        self.map.sector_index(id)
    }

    fn galactic_map(&self, account: &Account) -> Option<GalacticMap> {
        let map = &self.map;
        let indices: HashMap<_, _> = map
            .cells
            .iter()
            .enumerate()
            .map(|(index, (id, _))| (id.as_str(), index))
            .collect();
        let current_sector = *indices.get(map.sectors.get(account.sector)?.id.as_str())?;
        let sectors = map
            .cells
            .iter()
            .map(|(id, cell)| GalacticMapSector {
                id: id.clone(),
                name: map.sector(id).expect("catalog sector").name.clone(),
                cell: *cell,
            })
            .collect();
        let endpoints = |link: &SectorLink| link.sectors.each_ref().map(|id| indices[id.as_str()]);
        let enabled_count = map.enabled.len();
        Some(GalacticMap {
            sectors,
            links: map.links.iter().map(endpoints).collect(),
            wormhole_links: map
                .wormhole_links
                .iter()
                .filter(|link| account.traversed_wormholes.contains(&link.id))
                .map(endpoints)
                .filter(|indices| indices.iter().all(|&index| index < enabled_count))
                .collect(),
            current_sector,
            enabled_count,
        })
    }

    pub(super) fn load(&mut self, index: usize, now: Instant, tick: u64) -> io::Result<()> {
        let runtime = &self.runtimes[index];
        if runtime.is_none() {
            let sector = self.map.sectors[index].clone();
            self.runtimes[index] = Some(SectorRuntime::new(sector, self, now, tick)?);
        }
        Ok(())
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn benchmark_sector(&mut self, id: i64, minimum_radius: f64) -> usize {
        let mut sector = self.map.sectors[self.start].clone();
        sector.radius_x = sector.radius_x.max(minimum_radius);
        sector.radius_y = sector.radius_y.max(minimum_radius);
        let mut runtime = SectorRuntime::new(sector.clone(), self, Instant::now(), self.tick)
            .expect("create benchmark sector");
        sector.id = format!("npc-benchmark-{id}");
        runtime.sector.id.clone_from(&sector.id);
        let index = self.runtimes.len();
        self.map.sectors.push(sector);
        self.runtimes.push(Some(runtime));
        index
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn drop_benchmark_sector(&mut self, index: usize) {
        self.runtimes[index] = None;
    }

    #[cfg(feature = "benchmark-fixtures")]
    pub(super) fn discard_new_benchmark_sector(&mut self, index: usize) {
        assert_eq!(index + 1, self.runtimes.len());
        self.runtimes.pop();
        self.map.sectors.pop();
    }

    pub(super) fn indices(&self) -> impl Iterator<Item = usize> {
        self.runtimes
            .iter()
            .enumerate()
            .filter_map(|(index, sector)| sector.is_some().then_some(index))
    }

    pub(super) fn active(&self) -> impl Iterator<Item = &SectorRuntime> {
        self.runtimes.iter().flatten()
    }

    pub(super) fn active_mut(&mut self) -> impl Iterator<Item = &mut SectorRuntime> {
        self.runtimes.iter_mut().flatten()
    }

    pub(super) fn update_ids(&mut self, index: usize) {
        let next = self.next_entity_id;
        let ids = &mut self[index].running.world.ids;
        ids.next_entity = ids.next_entity.max(next);
    }

    pub(super) fn commit_ids(&mut self, index: usize) {
        self.next_entity_id = self
            .next_entity_id
            .max(self[index].running.world.ids.next_entity);
    }

    fn pair(&mut self, from: usize, to: usize) -> Option<(&mut SectorRuntime, &mut SectorRuntime)> {
        let [source, destination] = self.runtimes.get_disjoint_mut([from, to]).ok()?;
        Some((source.as_mut()?, destination.as_mut()?))
    }
}

impl Index<usize> for Sectors {
    type Output = SectorRuntime;

    fn index(&self, index: usize) -> &Self::Output {
        self.runtimes[index].as_ref().expect("loaded sector")
    }
}

impl IndexMut<usize> for Sectors {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        self.runtimes[index].as_mut().expect("loaded sector")
    }
}

enum GatePhase {
    Update(f64),
    Prepare,
    Finish,
}

// The transport lines up just outside the gate hull. Keep its approach
// clear and give the pilot behind it the usual open hold to follow.
fn hold_convoy_gate(world: &mut World, id: i64) -> bool {
    let now = world.tick as f64 * world.catalog.simulation.simulation_step;
    let hold = world.catalog.jump_gate_spec.state_hold_duration / 1000.0;
    let Some(gate) = portal_mut(world, id).filter(|gate| gate.opening_target == 1.0) else {
        return false;
    };
    gate.request_opening(1.0);
    gate.close_after = gate.close_after.max(now + hold);
    true
}

pub(super) enum NpcPhase {
    Dispatch,
    Update,
    AfterTick,
}

impl AuthoritativeSession {
    pub(super) fn send_galactic_map(&self, player_number: i64) {
        if let Some(account) = self.accounts.get(&player_number)
            && let Some(client) = &account.socket
            && let Some(map) = self.sectors.galactic_map(account)
        {
            send_control(
                &client.socket,
                ServerControl::GalacticMap(&map),
                &self.catalog,
            );
        }
    }

    pub(super) fn prepare_npc_players(&mut self, sector: usize) {
        let runtime = &self.sectors[sector];
        let sector_id = &runtime.sector.id;
        let dispatch = runtime.npcs.pirate_dispatch_due(runtime.running.world.tick);
        self.npc_players
            .resize_with(self.accounts.len(), NpcPlayer::default);
        for (account, player) in self.accounts.values().zip(&mut self.npc_players) {
            if player.observer_id != account.player_number {
                player.account.clone_from(&account.player_id);
                player.display_name.clone_from(&account.name);
            }
            player.observer_id = account.player_number;
            player.ship_id = account.ship_id;
            player.ship_dead = account
                .hidden
                .as_ref()
                .is_some_and(|entity| entity.model.object().dead);
            player.connected = account.socket.is_some();
            player.encounter_after = account.encounter_after;
            player.in_sector = account.sector == sector;
            let active = player.in_sector && account.playing && player.connected;
            player.mission_raid = (active && dispatch)
                .then(|| {
                    let position = runtime
                        .running
                        .world
                        .entity(account.ship_id)?
                        .model
                        .object()
                        .position;
                    account
                        .missions
                        .mission_raid(sector_id, &self.sectors.map, position)
                })
                .flatten();
            let bounty = active.then(|| account.missions.bounty(sector_id)).flatten();
            if bounty
                != player
                    .bounty
                    .as_ref()
                    .map(|b| (b.name.as_str(), b.ship.as_str(), b.field, b.loadout))
            {
                player.bounty = bounty.map(|(name, ship, field, loadout)| Bounty {
                    name: name.into(),
                    ship: ship.into(),
                    field,
                    loadout,
                });
            }
        }
    }

    pub(super) fn run_npcs(&mut self, index: usize, phase: NpcPhase) {
        let sector = &mut self.sectors[index];
        let world = NpcWorld {
            running: &mut sector.running,
            regions: &mut sector.regions,
            players: &mut self.npc_players,
            next_observer_id: &mut self.next_player_number,
            inputs: &mut self.inputs,
        };
        let mut intercepted = Vec::new();
        match phase {
            NpcPhase::Dispatch => intercepted = sector.npcs.dispatch(world),
            NpcPhase::Update => sector.npcs.update(world),
            NpcPhase::AfterTick if !self.events.is_empty() => {
                sector.npcs.after_tick(world, &self.events)
            }
            NpcPhase::AfterTick => {}
        }
        if matches!(phase, NpcPhase::AfterTick) {
            // The account registry stays in the order used to build the NPC roster.
            for (account, player) in self.accounts.values_mut().zip(&self.npc_players) {
                debug_assert_eq!(account.player_number, player.observer_id);
                account.encounter_after = player.encounter_after;
            }
        }
        for message in sector.npcs.drain_messages() {
            let control = ServerControl::Chat {
                channel: 0,
                sender: &message.sender,
                sender_role: message.role,
                text: &message.text,
                cargo_demand: message.cargo_demand,
            };
            if let Some(recipient) = message.recipient {
                if let Some(client) = self
                    .player_numbers_by_id
                    .get(&recipient)
                    .and_then(|id| self.accounts.get(id))
                    .and_then(|account| account.socket.as_ref())
                {
                    send_control(&client.socket, control, &self.catalog);
                }
            } else {
                for account in self
                    .accounts
                    .values()
                    .filter(|account| account.sector == index)
                {
                    if sector.running.world.player(account.player_number).is_some()
                        && let Some(client) = &account.socket
                    {
                        send_control(&client.socket, control, &self.catalog);
                    }
                }
            }
        }
        for observer in intercepted {
            let account = self.accounts.get_mut(&observer).expect("active pilot");
            let sector = &self.sectors[index];
            let position = sector
                .running
                .world
                .entity(account.ship_id)
                .expect("intercepted ship")
                .model
                .object()
                .position;
            account
                .missions
                .mark_raided(&sector.sector.id, &self.sectors.map, position);
            self.mark_dirty(observer, true);
        }
    }

    pub(super) fn request_gate_access(&mut self, id: i64, gate_id: u64) {
        if let Ok(gate_id) = i64::try_from(gate_id)
            && let Some(account) = self.accounts.get_mut(&id)
            && eligible_gate_access(
                &self.sectors[account.sector].running.world,
                account.ship_id,
                gate_id,
            )
        {
            account.gate_access.request(gate_id);
        }
    }

    pub(super) fn update_gates(&mut self, sector: usize, dt: f64) {
        self.gate_phase(sector, GatePhase::Update(dt));
    }

    pub(super) fn prepare_portals(&mut self, sector: usize) {
        self.gate_phase(sector, GatePhase::Prepare);
    }

    pub(super) fn finish_portals(&mut self, sector: usize) {
        self.gate_phase(sector, GatePhase::Finish);
    }

    pub(super) fn update_gate_access(&mut self, sector: usize, dt: f64) {
        let random = &mut self.dialog_random;
        let catalog = &self.catalog;
        let runtime = &mut self.sectors[sector];
        let world = &mut runtime.running.world;
        let mut granted_endpoints = smallvec::SmallVec::<[PortalEndpoint; 4]>::new();
        let requests = runtime
            .npcs
            .convoys()
            .filter_map(|group| {
                let Order::Gate(point) = group.order else {
                    return None;
                };
                let id = world.portal_ids().find(|&id| {
                    portal(world, id).is_some_and(|gate| gate.object.position == point)
                })?;
                eligible_gate_access(world, group.ship_id, id).then_some((group.ship_id, id))
            })
            .collect::<smallvec::SmallVec<[_; 2]>>();
        for (ship_id, gate_id) in requests {
            if hold_convoy_gate(world, gate_id) {
                continue;
            }
            let group = runtime.npcs.convoy_mut(ship_id).unwrap();
            group.gate_access.request(gate_id);
            let (_, endpoint) =
                advance_gate_access(world, &mut group.gate_access, ship_id, true, dt);
            granted_endpoints.extend(endpoint);
        }
        for account in self
            .accounts
            .values_mut()
            .filter(|account| account.sector == sector)
        {
            let Some(gate_id) = account.gate_access.gate_id() else {
                continue;
            };
            let (reply, endpoint) = advance_gate_access(
                world,
                &mut account.gate_access,
                account.ship_id,
                account.socket.is_some(),
                dt,
            );
            let Some(socket) = account.socket.as_ref().map(|client| &client.socket) else {
                continue;
            };
            let Some(gate) = portal(world, gate_id) else {
                continue;
            };
            for (active, messages) in [
                (reply.pending, &catalog.jump_gate_dialog.access_pending),
                (reply.granted, &catalog.jump_gate_dialog.access_granted),
            ] {
                if active && !messages.is_empty() {
                    let text = &messages[choose_dialog(random, messages.len())];
                    send_control(socket, gate_chat(gate, text), catalog);
                }
            }
            granted_endpoints.extend(endpoint);
        }
        for endpoint in granted_endpoints {
            if let Some(destination) = self.destination_sector(sector, &endpoint)
                && let Some((source, destination)) = self.sectors.pair(sector, destination)
            {
                connect_portals(
                    &mut source.running.world,
                    &endpoint,
                    &mut destination.running.world,
                );
            }
        }
    }

    fn gate_phase(&mut self, sector: usize, phase: GatePhase) {
        let mut effects = {
            let runtime = &mut self.sectors[sector];
            let active = |account: &Account| account.sector == sector && account.playing;
            let players = self
                .accounts
                .values()
                .filter(|account| active(account))
                .map(|account| PortalPlayer {
                    player_number: account.player_number,
                    ship_id: account.ship_id,
                    travelled_tick: account.travelled_tick,
                    display_name: &account.name,
                    hidden_position: account
                        .hidden
                        .as_ref()
                        .map(|entity| entity.model.object().position),
                });
            // A waiting transport still occupies a gate. Only check crossings on
            // the assigned approach or during transit, never at stray wormholes.
            let players = players.chain(runtime.npcs.convoys().filter(|group| {
                matches!(phase, GatePhase::Update(_))
                    || matches!(group.order, Order::Gate(point) if point.distance(group.position) < 1000.0)
                    || runtime.running.world.entity(group.ship_id).and_then(super::hangar::ship_ref)
                        .is_some_and(|ship| ship.craft.transit_gate.is_some())
            }).map(|group| PortalPlayer {
                player_number: group.observer_id,
                ship_id: group.ship_id,
                travelled_tick: None,
                display_name: "",
                hidden_position: None,
            }).collect::<smallvec::SmallVec<[_; 2]>>());
            let world = &mut runtime.running.world;
            let traffic = &mut runtime.traffic;
            let mut effects = std::mem::take(&mut runtime.effects);
            match phase {
                GatePhase::Update(dt) => traffic.update_gates(world, players, dt, &mut effects),
                GatePhase::Prepare => traffic.prepare(world, players, &mut effects),
                GatePhase::Finish => traffic.finish(
                    world,
                    |id| {
                        self.accounts
                            .get(&id)
                            .filter(|account| active(account))
                            .map_or("", |account| &account.name)
                    },
                    &mut effects,
                ),
            }
            effects
        };
        for notice in effects.notices.drain(..) {
            self.broadcast_gate_notice(sector, &notice);
        }
        for action in effects.travel.drain(..) {
            match action {
                TransitAction::OpenDestination(entrance) => {
                    if let Some(destination) = self.destination_sector(sector, &entrance)
                        && let Some((source, destination)) = self.sectors.pair(sector, destination)
                    {
                        request_destination_opening(
                            &mut source.running.world,
                            &entrance,
                            &mut destination.running.world,
                        );
                    }
                }
                TransitAction::Arrive {
                    player_number,
                    ship_id,
                    player_name,
                    departure,
                } => self.arrive(sector, player_number, ship_id, &player_name, &departure),
            }
        }
        self.sectors[sector].effects = effects;
    }

    fn destination_sector(&mut self, source: usize, endpoint: &PortalEndpoint) -> Option<usize> {
        let index = self.sectors.index_of(&endpoint.destination_sector)?;
        let tick = self.sectors[source].running.world.tick;
        self.sectors.load(index, Instant::now(), tick).ok()?;
        self.sectors.update_ids(index);
        Some(index)
    }

    fn broadcast_gate_notice(&mut self, sector: usize, notice: &GateNotice) {
        let world = &self.sectors[sector].running.world;
        let Some(gate) = portal(world, notice.gate_id) else {
            return;
        };
        let text = notice.text(&self.catalog, |count| {
            choose_dialog(&mut self.dialog_random, count)
        });
        let message = notice.control(gate, &text);
        for account in self
            .accounts
            .values()
            .filter(|account| account.sector == sector)
        {
            if world.player(account.player_number).is_some()
                && let Some(client) = &account.socket
            {
                send_control(&client.socket, message, &self.catalog);
            }
        }
    }

    fn arrive(
        &mut self,
        source_index: usize,
        player_number: i64,
        ship_id: i64,
        player_name: &str,
        departure: &PortalEndpoint,
    ) {
        let Some(destination_index) = self.destination_sector(source_index, departure) else {
            return;
        };
        let Some((source, destination)) = self.sectors.pair(source_index, destination_index) else {
            return;
        };
        let Some(exit_id) = connect_portals(
            &mut source.running.world,
            departure,
            &mut destination.running.world,
        ) else {
            return;
        };
        let exit = portal(&destination.running.world, exit_id).expect("connected exit");
        let arrival = SectorArrival::from_portal(exit);
        let group = source.npcs.convoy(ship_id);
        let account = match group {
            Some(group) => self
                .player_numbers_by_id
                .get(&group.owner)
                .and_then(|id| self.accounts.get_mut(id)),
            None => self.accounts.get_mut(&player_number),
        };
        let Some(account) = account else { return };
        let transport = if group.is_some() {
            // Never move the transport or advance its route on a stray crossing.
            let Some(plan) = portal(&source.running.world, departure.id)
                .and_then(|gate| account.missions.crossing_transport(ship_id, gate))
            else {
                if let Some(ship) = source
                    .running
                    .world
                    .entity_mut(ship_id)
                    .and_then(super::hangar::ship_mut)
                {
                    ship.craft.transit_time = 0.0;
                }
                return;
            };
            Some(plan)
        } else {
            None
        };
        let arrival_message = exit.gate.as_ref().map(|_| {
            let text = arrival_text(
                &self.catalog,
                departure,
                if player_name.is_empty() {
                    "pilot"
                } else {
                    player_name
                },
                |count| choose_dialog(&mut self.dialog_random, count),
            );
            (exit.object.name.clone(), text)
        });
        let travelled_tick = source.running.world.tick;
        if !transfer_player(
            &mut source.running.world,
            &mut destination.running.world,
            player_number,
            ship_id,
            arrival,
        ) {
            return;
        }
        if let Some(plan) = transport {
            let mut group = source
                .npcs
                .take_convoy(
                    NpcWorld {
                        running: &mut source.running,
                        regions: &mut source.regions,
                        players: &mut self.npc_players,
                        next_observer_id: &mut self.next_player_number,
                        inputs: &mut self.inputs,
                    },
                    ship_id,
                )
                .expect("validated transport");
            // Transfer the same hull, cargo, observer and damage. The transport
            // clears the exit before waiting for the escort to catch up.
            group.position = arrival.position;
            let owner = account.player_number;
            let next_stop = &plan.route[plan.state.next];
            plan.state.traveled += plan.state.section_start.distance(next_stop.position);
            plan.state.section_start = arrival.position;
            plan.state.next += 1;
            plan.state.following_gate = false;
            account.missions.refresh_active();
            destination.npcs.add_convoy(group);
            self.inputs.remove(&player_number);
            self.sync_regions(destination_index, Some(arrival.position));
            self.mark_dirty(owner, false);
            return;
        }
        if let Some(gate) = portal(&source.running.world, departure.id)
            && account.missions.follow_gate(&source.running.world, gate)
        {
            // The new order takes effect on the next tick.
            hold_convoy_gate(&mut source.running.world, departure.id);
        }
        account.sector = destination_index;
        account.arrival_message = arrival_message;
        if !departure.jump_gate {
            account
                .traversed_wormholes
                .insert(departure.connection_id.clone());
        }
        reset_location(account, arrival, travelled_tick);
        self.inputs.remove(&player_number);
        self.sync_regions(destination_index, None);
        self.mark_dirty(player_number, false);
        self.send_snapshot(player_number);
    }
}

pub(super) fn reset_location(account: &mut Account, arrival: SectorArrival, tick: u64) {
    account.position = arrival.position;
    account.travelled_tick = Some(tick);
    account.gate_access.cancel();
    account.selection = ObserverSelection::new(true);
    account.writer = SnapshotWriter::default();
    account.delivery.clear_pending();
    account.delivery.require_load();
    account.welcome_pending = true;
    account.inputs.discard_pending(Input::default());
}

fn choose_dialog(random: &mut SeededRandom, count: usize) -> usize {
    (random.next_float() * count as f64) as usize
}

#[cfg(test)]
mod tests {
    use crate::game_server::Session;
    use crate::protocol::SimulationEvent;
    use crate::utilities::vector::Vector;

    use super::*;

    #[test]
    fn all_seed_25_wormholes_spawn_and_require_discovery() {
        let catalog = Arc::new(Catalog::load().unwrap());
        let mut session = AuthoritativeSession::new(25.0, Arc::clone(&catalog)).unwrap();
        let player = session.create_account(Instant::now()).unwrap();
        let map = &session.sectors.map;
        assert_eq!(map.enabled.len(), map.sectors.len());
        assert_eq!(map.wormhole_links.len(), 44);

        let portals: HashMap<_, _> = map
            .sectors
            .iter()
            .map(|sector| {
                let spawned = build_sector_portals(map, &sector.id, &catalog).unwrap();
                (sector.id.as_str(), spawned.portals)
            })
            .collect();
        for link in &map.wormhole_links {
            let [a, b] = link.sectors.each_ref();
            for (source, destination) in [(a, b), (b, a)] {
                assert!(portals[source.as_str()].iter().any(|portal| {
                    portal.gate.is_none()
                        && portal.connection_id == link.id
                        && portal.destination_sector == *destination
                }));
            }
        }

        let account = session.accounts.get_mut(&player).unwrap();
        let unexplored = session.sectors.galactic_map(account).unwrap();
        assert!(unexplored.wormhole_links.is_empty());
        account
            .traversed_wormholes
            .extend(map.wormhole_links.iter().map(|link| link.id.clone()));
        let explored = session.sectors.galactic_map(account).unwrap();
        assert_eq!(explored.wormhole_links.len(), map.wormhole_links.len());
    }

    #[tokio::test]
    async fn wormhole_travel_marks_both_ends_for_the_traveler_after_reload() {
        let catalog = Arc::new(Catalog::load().unwrap());
        let path = std::env::temp_dir().join(format!("unicorn-wormhole-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        let db = path.join("world.sqlite");
        let backups = path.join("backups");
        let now = Instant::now();
        let mut session = AuthoritativeSession::new(25.0, Arc::clone(&catalog)).unwrap();
        session.open_player_accounts(&db, backups.clone()).unwrap();
        let map = &session.sectors.map;
        let link = map
            .wormhole_links
            .iter()
            .find(|link| link.id == "deikoon/glaukos")
            .expect("a wormhole across the former sector limit");
        let [source, destination] = link
            .sectors
            .each_ref()
            .map(|id| session.sectors.index_of(id).unwrap());
        let connection = link.id.clone();
        session.sectors.load(source, now, 0).unwrap();
        session.sectors.start = source;

        let player = session.create_account(now).unwrap();
        session.play(player);
        let account = session.accounts.get(&player).unwrap();
        let player_id = account.player_id.clone();
        let ship_id = account.ship_id;
        let initial_map = session.sectors.galactic_map(account).unwrap();
        assert!(initial_map.wormhole_links.is_empty());
        assert_eq!(initial_map.sectors.len(), session.sectors.map.sectors.len());
        assert_eq!(initial_map.enabled_count, session.sectors.map.enabled.len());
        assert_eq!(
            initial_map.sectors[initial_map.current_sector].id,
            session.sectors.map.sectors[source].id
        );
        let world = &mut session.sectors[source].running.world;
        let (entrance_id, position) = world
            .portal_ids()
            .filter_map(|id| portal(world, id))
            .find(|portal| portal.gate.is_none() && portal.connection_id == connection)
            .map(|portal| (portal.object.id, portal.object.position))
            .expect("wormhole entrance");
        assert!(account.traversed_wormhole_ids(world).is_empty());
        let EntityKind::Ship(ship) = &mut world.entity_mut(ship_id).unwrap().model else {
            panic!("player ship missing");
        };
        ship.craft.docked_to = None;
        ship.craft.object.position = position;
        ship.craft.object.velocity = Vector::ZERO;

        for _ in 0..240 {
            session.tick(1);
            if session.accounts.get(&player).unwrap().sector == destination {
                break;
            }
            tokio::task::yield_now().await;
        }
        let account = session.accounts.get(&player).unwrap();
        assert_eq!(account.sector, destination);
        assert!(account.welcome_pending);
        let revealed_map = session.sectors.galactic_map(account).unwrap();
        assert_eq!(revealed_map.sectors, initial_map.sectors);
        assert_eq!(revealed_map.links, initial_map.links);
        let [[from, to]] = revealed_map.wormhole_links.as_slice() else {
            panic!("only the traversed wormhole should be revealed");
        };
        let revealed_ends = [*from, *to].map(|index| revealed_map.sectors[index].id.as_str());
        assert!(revealed_ends.contains(&session.sectors.map.sectors[source].id.as_str()));
        assert!(revealed_ends.contains(&session.sectors.map.sectors[destination].id.as_str()));
        assert_eq!(
            revealed_map.sectors[revealed_map.current_sector].id,
            session.sectors.map.sectors[destination].id
        );
        let destination_world = &session.sectors[destination].running.world;
        let exit_id = destination_world
            .portal_ids()
            .find(|&id| portal(destination_world, id).unwrap().connection_id == connection)
            .expect("wormhole exit");
        assert_ne!(exit_id, entrance_id);
        assert_eq!(account.traversed_wormhole_ids(destination_world), [exit_id]);
        let source_world = &session.sectors[source].running.world;
        assert_eq!(account.traversed_wormhole_ids(source_world), [entrance_id]);

        session.sectors.start = destination;
        let spectator = session.create_account(now).unwrap();
        session.play(spectator);
        let spectator = session.accounts.get(&spectator).unwrap();
        assert!(
            spectator
                .traversed_wormhole_ids(&session.sectors[destination].running.world)
                .is_empty()
        );
        assert!(
            session
                .sectors
                .galactic_map(spectator)
                .unwrap()
                .wormhole_links
                .is_empty()
        );

        session
            .shutdown(tokio::time::Instant::now() + std::time::Duration::from_secs(5))
            .await
            .unwrap();
        drop(session);

        let mut reloaded = AuthoritativeSession::new(25.0, catalog).unwrap();
        reloaded.open_player_accounts(&db, backups).unwrap();
        let player = reloaded.load_account(&player_id, now).unwrap().unwrap();
        let account = reloaded.accounts.get(&player).unwrap();
        assert_eq!(account.sector, destination);
        assert_eq!(
            account.traversed_wormhole_ids(&reloaded.sectors[destination].running.world),
            [exit_id]
        );
        assert_eq!(
            reloaded
                .sectors
                .galactic_map(account)
                .unwrap()
                .wormhole_links,
            revealed_map.wormhole_links
        );

        reloaded.play(player);
        let world = &mut reloaded.sectors[destination].running.world;
        let EntityKind::Ship(ship) = &mut world.entity_mut(ship_id).unwrap().model else {
            panic!("reloaded ship missing");
        };
        ship.fuel = 0.0;
        reloaded.respawn(player);
        let account = reloaded.accounts.get(&player).unwrap();
        assert_ne!(account.ship_id, ship_id);
        assert!(account.traversed_wormholes.contains(&connection));

        reloaded
            .shutdown(tokio::time::Instant::now() + std::time::Duration::from_secs(5))
            .await
            .unwrap();
        drop(reloaded);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[tokio::test]
    async fn gate_travel_routes_events_and_restores_a_pilot_who_can_respawn() {
        let catalog = Arc::new(Catalog::load().unwrap());
        let path = std::env::temp_dir().join(format!("unicorn-transit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        let db = path.join("world.sqlite");
        let backups = path.join("backups");
        let mut session = AuthoritativeSession::new(25.0, Arc::clone(&catalog)).unwrap();
        session.open_player_accounts(&db, backups.clone()).unwrap();
        let start = session.sectors.start;
        let id = session.create_account(Instant::now()).unwrap();
        session.play(id);
        let spectator = session.create_account(Instant::now()).unwrap();
        session.play(spectator);
        let ship_id = session.accounts.get(&id).unwrap().ship_id;
        let player_id = session.accounts.get(&id).unwrap().player_id.clone();
        session.accounts.get_mut(&id).unwrap().name = "Arriving pilot".into();

        let world = &mut session.sectors[start].running.world;
        let (destination, position) = world
            .entities()
            .find_map(|entity| {
                if let EntityKind::Portal(portal) = &entity.model
                    && portal.gate.is_some()
                {
                    Some((portal.destination_sector.clone(), portal.object.position))
                } else {
                    None
                }
            })
            .expect("starting sector has a jump gate");
        let EntityKind::Ship(ship) = &mut world.entity_mut(ship_id).unwrap().model else {
            panic!("player ship missing");
        };
        ship.craft.docked_to = None;
        ship.craft.object.position = position;
        ship.craft.object.velocity = Vector::ZERO;
        ship.craft.object.rotation = 0.75;
        ship.fuel = 7.5;
        let destination_index = session.sectors.index_of(&destination).unwrap();
        assert!(session.sectors.runtimes[destination_index].is_none());

        for _ in 0..240 {
            session.tick(1);
            if session.accounts.get(&id).unwrap().sector == destination_index {
                break;
            }
            tokio::task::yield_now().await;
        }
        let account = session.accounts.get(&id).unwrap();
        assert_eq!(account.sector, destination_index);
        assert_eq!(account.ship_id, ship_id);
        assert!(account.delivery.needs_load() && account.welcome_pending);
        assert!(
            account
                .arrival_message
                .as_ref()
                .is_some_and(|(_, text)| text.contains("Arriving pilot"))
        );
        assert_eq!(session.accounts.get(&spectator).unwrap().sector, start);
        let source = &session.sectors[start].running.world;
        let destination_world = &session.sectors[destination_index].running.world;
        assert!(source.entity(ship_id).is_none() && source.player(id).is_none());
        assert!(source.player(spectator).is_some() && destination_world.player(id).is_some());
        let EntityKind::Ship(arrived) = &destination_world.entity(ship_id).unwrap().model else {
            panic!("arrival ship missing");
        };
        assert_eq!(arrived.craft.object.rotation, 0.75);
        assert_eq!(arrived.fuel, 7.5);
        assert!(arrived.craft.transit_time > 0.0);

        session.events.clear();
        session.events.extend([spectator, id].map(|player_number| {
            SimulationEvent::ModuleChanged {
                module: "searchLight".into(),
                player_number,
                active: true,
            }
        }));
        for (sector, pilot) in [(start, spectator), (destination_index, id)] {
            session.send_world_sounds(sector);
            let [sound] = session.sounds.as_slice() else {
                panic!("each sector routes one module sound");
            };
            assert_eq!(sound.by, pilot);
            assert_eq!(sound.id, session.accounts.get(&pilot).unwrap().ship_id);
        }
        session
            .shutdown(tokio::time::Instant::now() + std::time::Duration::from_secs(5))
            .await
            .unwrap();
        drop(session);

        let mut reloaded = AuthoritativeSession::new(25.0, catalog).unwrap();
        reloaded.open_player_accounts(&db, backups).unwrap();
        assert!(reloaded.accounts.is_empty());
        let id = reloaded
            .load_account(&player_id, Instant::now())
            .unwrap()
            .unwrap();
        let account = reloaded.accounts.get(&id).unwrap();
        assert_eq!(account.sector, destination_index);
        assert_eq!(account.ship_id, ship_id);
        let Some(EntityKind::Ship(arrived)) = account.hidden.as_ref().map(|entity| &entity.model)
        else {
            panic!("saved passenger ship missing");
        };
        assert_eq!(arrived.fuel, 7.5);
        assert!(arrived.craft.transit_time > 0.0);
        reloaded.play(id);
        let stranded = Vector::new(1_000_000.0, 1_000_000.0);
        let source = &mut reloaded.sectors[destination_index];
        assert!(source.regions.nearest_station(stranded).is_none());
        let EntityKind::Ship(stranded_ship) =
            &mut source.running.world.entity_mut(ship_id).unwrap().model
        else {
            panic!("reloaded ship missing");
        };
        stranded_ship.craft.object.position = stranded;
        stranded_ship.fuel = 0.0;
        reloaded.respawn(id);
        let account = reloaded.accounts.get(&id).unwrap();
        assert_eq!(account.sector, start);
        assert_ne!(account.ship_id, ship_id);
        assert!(
            account.welcome_pending && account.respawn_pending && account.delivery.needs_load()
        );
        let source = &reloaded.sectors[destination_index].running.world;
        assert!(source.player(id).is_none() && source.entity(ship_id).is_none());
        let destination = &reloaded.sectors[start].running.world;
        assert_eq!(destination.player(id).unwrap().ship_id, account.ship_id);
        let EntityKind::Ship(replacement) = &destination.entity(account.ship_id).unwrap().model
        else {
            panic!("replacement ship missing");
        };
        let station = destination
            .entity(replacement.craft.docked_to.unwrap())
            .unwrap();
        assert!(matches!(station.model, EntityKind::Station(_)));
        assert_eq!(
            replacement.craft.object.position,
            station.model.object().position
        );

        reloaded
            .shutdown(tokio::time::Instant::now() + std::time::Duration::from_secs(5))
            .await
            .unwrap();
        drop(reloaded);
        std::fs::remove_dir_all(path).unwrap();
    }
}
