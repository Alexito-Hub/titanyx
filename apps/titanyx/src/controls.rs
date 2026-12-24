//! Controles del usuario (`data/controls.toml`): qué tecla y qué botón del
//! mando activan cada botón de la consola, por consola y por jugador.
//!
//! Solo se guardan los cambios. Al buscar una asignación manda la de la
//! consola; si no hay, la de «Todas las consolas», y si no, la de serie. Así,
//! cambiar un botón en «Todas» llega a cada consola que no lo haya tocado.
//!
//! ```toml
//! [general.player-1.keyboard]
//! b = ["K"]
//! [snes.player-2.gamepad]
//! a = ["right-shoulder"]
//! ```

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use eframe::egui::{self, Key};
use serde::de::{Error as _, IntoDeserializer, value::StrDeserializer};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use titanyx_ipc::controls::{GamepadMap, MAX_PLAYERS, PadInput, PadTarget, default_gamepad_map};
use titanyx_launcher::{System, WiiController};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Device {
    #[default]
    Keyboard,
    Gamepad,
}

/// Una tecla o un control del mando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Key(Key),
    Pad(PadInput),
}

impl Input {
    pub fn device(self) -> Device {
        match self {
            Self::Key(_) => Device::Keyboard,
            Self::Pad(_) => Device::Gamepad,
        }
    }
}

// En el fichero, ambos son un nombre: «Enter», «left-trigger»…
impl Serialize for Input {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Key(key) => serializer.serialize_str(key.name()),
            Self::Pad(input) => input.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Input {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        let as_pad: StrDeserializer<'_, D::Error> = name.as_str().into_deserializer();
        PadInput::deserialize(as_pad)
            .map(Self::Pad)
            .ok()
            .or_else(|| Key::from_name(&name).map(Self::Key))
            .ok_or_else(|| D::Error::custom(format!("control desconocido: {name}")))
    }
}

/// Consola que se configura; `None` = todas.
pub type Scope = Option<System>;

type Bindings = BTreeMap<PadTarget, Vec<Input>>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct PlayerChanges {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    keyboard: Bindings,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    gamepad: Bindings,
}

impl PlayerChanges {
    fn device(&self, device: Device) -> &Bindings {
        match device {
            Device::Keyboard => &self.keyboard,
            Device::Gamepad => &self.gamepad,
        }
    }

    fn device_mut(&mut self, device: Device) -> &mut Bindings {
        match device {
            Device::Keyboard => &mut self.keyboard,
            Device::Gamepad => &mut self.gamepad,
        }
    }
}

/// Perfil (`general` o id de consola) → jugador (`player-1`…) → cambios.
type Profiles = BTreeMap<String, BTreeMap<String, PlayerChanges>>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct ControlsFile {
    /// Qué mando se conecta a la Wii.
    #[serde(default, rename = "wii-controller")]
    wii_controller: WiiController,
    #[serde(flatten)]
    profiles: Profiles,
}

#[derive(Debug, Clone, Default)]
pub struct Controls {
    file: ControlsFile,
    path: PathBuf,
}

impl Controls {
    pub fn load(path: &Path) -> Self {
        let file = match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|error| {
                // El siguiente cambio reescribirá el fichero: se aparta una copia.
                tracing::warn!(%error, "controls.toml no es válido; se usan los controles de serie");
                let _ = std::fs::copy(path, path.with_extension("toml.invalid"));
                ControlsFile::default()
            }),
            Err(_) => ControlsFile::default(),
        };
        Self {
            file,
            path: path.to_path_buf(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let text = toml::to_string_pretty(&self.file).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, text).map_err(|e| e.to_string())
    }

    pub fn wii_controller(&self) -> WiiController {
        self.file.wii_controller
    }

    pub fn set_wii_controller(&mut self, controller: WiiController) {
        self.file.wii_controller = controller;
    }

    fn change(
        &self,
        scope: Scope,
        player: usize,
        device: Device,
        target: PadTarget,
    ) -> Option<&Vec<Input>> {
        self.file
            .profiles
            .get(profile_key(scope))?
            .get(&player_key(player))?
            .device(device)
            .get(&target)
    }

    /// Lo que valdría en `scope` si no tuviera cambios propios.
    fn inherited(
        &self,
        scope: Scope,
        player: usize,
        device: Device,
        target: PadTarget,
    ) -> Vec<Input> {
        if scope.is_some()
            && let Some(inputs) = self.change(None, player, device, target)
        {
            return inputs.clone();
        }
        // Cada consola tiene su propio reparto de serie: un control que el
        // usuario ya dio a otro botón no puede activar también el de serie.
        let mut inputs = default_inputs(scope, player, device, target);
        inputs.retain(|input| !self.is_taken(scope, player, device, target, *input));
        inputs
    }

    /// ¿El usuario asignó `input` a un botón distinto de `target`?
    fn is_taken(
        &self,
        scope: Scope,
        player: usize,
        device: Device,
        target: PadTarget,
        input: Input,
    ) -> bool {
        PadTarget::ALL
            .into_iter()
            .filter(|&other| other != target)
            .any(|other| {
                self.change(scope, player, device, other)
                    .or_else(|| self.change(None, player, device, other))
                    .is_some_and(|inputs| inputs.contains(&input))
            })
    }

    /// Asignación vigente. Vacía = sin asignar.
    pub fn inputs(
        &self,
        scope: Scope,
        player: usize,
        device: Device,
        target: PadTarget,
    ) -> Vec<Input> {
        self.change(scope, player, device, target)
            .cloned()
            .unwrap_or_else(|| self.inherited(scope, player, device, target))
    }

    /// ¿La asignación se cambió en este mismo perfil?
    pub fn is_changed(
        &self,
        scope: Scope,
        player: usize,
        device: Device,
        target: PadTarget,
    ) -> bool {
        self.change(scope, player, device, target).is_some()
    }

    pub fn has_changes(&self, scope: Scope, player: usize) -> bool {
        self.file
            .profiles
            .get(profile_key(scope))
            .is_some_and(|players| players.contains_key(&player_key(player)))
    }

    fn set(
        &mut self,
        scope: Scope,
        player: usize,
        device: Device,
        target: PadTarget,
        inputs: Vec<Input>,
    ) {
        let same_as_inherited = self.inherited(scope, player, device, target) == inputs;
        let players = self
            .file
            .profiles
            .entry(profile_key(scope).to_owned())
            .or_default();
        let changes = players.entry(player_key(player)).or_default();
        if same_as_inherited {
            changes.device_mut(device).remove(&target);
        } else {
            changes.device_mut(device).insert(target, inputs);
        }
        // Sin restos vacíos: `has_changes` y el fichero reflejan solo cambios reales.
        if *changes == PlayerChanges::default() {
            players.remove(&player_key(player));
        }
        if players.is_empty() {
            self.file.profiles.remove(profile_key(scope));
        }
    }

    /// Asigna `input` a `target`. Si ya lo usaba otro botón del mismo jugador,
    /// ese otro se queda con lo que tenía `target` (intercambio): nunca hay
    /// dos botones con el mismo control ni uno que se quede sin querer sin él.
    pub fn assign(&mut self, scope: Scope, player: usize, target: PadTarget, input: Input) {
        let device = input.device();
        let previous = self.inputs(scope, player, device, target);
        for other in PadTarget::ALL.into_iter().filter(|&other| other != target) {
            let mut inputs = self.inputs(scope, player, device, other);
            if !inputs.contains(&input) {
                continue;
            }
            inputs.retain(|&i| i != input);
            if inputs.is_empty() {
                inputs = previous.iter().copied().filter(|&i| i != input).collect();
            }
            self.set(scope, player, device, other, inputs);
        }
        self.set(scope, player, device, target, vec![input]);
    }

    pub fn clear(&mut self, scope: Scope, player: usize, device: Device, target: PadTarget) {
        self.set(scope, player, device, target, Vec::new());
    }

    /// Descarta los cambios de un jugador en este perfil.
    pub fn reset(&mut self, scope: Scope, player: usize) {
        if let Some(players) = self.file.profiles.get_mut(profile_key(scope)) {
            players.remove(&player_key(player));
            if players.is_empty() {
                self.file.profiles.remove(profile_key(scope));
            }
        }
    }

    /// Otro jugador que ya usa esa tecla (el teclado es compartido).
    pub fn other_player_with_key(&self, scope: Scope, player: usize, key: Key) -> Option<usize> {
        (0..MAX_PLAYERS).filter(|&p| p != player).find(|&p| {
            PadTarget::ALL.into_iter().any(|t| {
                self.inputs(scope, p, Device::Keyboard, t)
                    .contains(&Input::Key(key))
            })
        })
    }

    /// Botones del mando de cada jugador para lanzar un juego de `system`.
    pub fn gamepad_maps(&self, system: System) -> Vec<GamepadMap> {
        (0..MAX_PLAYERS)
            .map(|player| {
                self.resolved(system, player, Device::Gamepad)
                    .filter_map(|(target, input)| match input {
                        Input::Pad(pad) => Some((target, pad)),
                        Input::Key(_) => None,
                    })
                    .collect()
            })
            .collect()
    }

    /// Jugadores con alguna tecla: juegan aunque no tengan mando.
    pub fn keyboard_players(&self, system: System) -> [bool; MAX_PLAYERS] {
        std::array::from_fn(|player| {
            self.resolved(system, player, Device::Keyboard)
                .next()
                .is_some()
        })
    }

    /// Teclado de los cuatro jugadores para una partida de `system`.
    pub fn game_keyboard(&self, system: System) -> GameKeyboard {
        let bindings = (0..MAX_PLAYERS)
            .flat_map(|player| {
                self.resolved(system, player, Device::Keyboard).filter_map(
                    move |(target, input)| match input {
                        Input::Key(key) => Some(KeyBinding {
                            key,
                            player,
                            target,
                        }),
                        Input::Pad(_) => None,
                    },
                )
            })
            .collect();
        GameKeyboard {
            bindings,
            held: HashMap::new(),
        }
    }

    fn resolved(
        &self,
        system: System,
        player: usize,
        device: Device,
    ) -> impl Iterator<Item = (PadTarget, Input)> {
        PadTarget::ALL.into_iter().flat_map(move |target| {
            self.inputs(Some(system), player, device, target)
                .into_iter()
                .map(move |input| (target, input))
        })
    }
}

fn profile_key(scope: Scope) -> &'static str {
    scope.map_or("general", System::id)
}

fn player_key(player: usize) -> String {
    format!("player-{}", player + 1)
}

/// Consolas con sticks: el teclado se reparte como en los emuladores de PC,
/// con las dos manos sobre las letras.
fn is_stick_console(system: System) -> bool {
    matches!(
        system,
        System::Ps2 | System::GameCube | System::Wii | System::Ps3 | System::Ps4
    )
}

fn default_inputs(scope: Scope, player: usize, device: Device, target: PadTarget) -> Vec<Input> {
    use PadTarget as T;
    if device == Device::Gamepad {
        // En el mando de GameCube, A es el botón grande bajo el pulgar y B, X e
        // Y lo rodean: se respeta la posición, no la letra.
        let by_position = match (scope, target) {
            (Some(System::GameCube | System::Wii), T::A) => Some(PadInput::South),
            (Some(System::GameCube | System::Wii), T::B) => Some(PadInput::West),
            (Some(System::GameCube | System::Wii), T::X) => Some(PadInput::East),
            (Some(System::GameCube | System::Wii), T::Y) => Some(PadInput::North),
            _ => None,
        };
        return match by_position {
            Some(input) => vec![Input::Pad(input)],
            None => default_gamepad_map()
                .into_iter()
                .filter(|(t, _)| *t == target)
                .map(|(_, input)| Input::Pad(input))
                .collect(),
        };
    }
    // El teclado de serie es solo del jugador 1; los demás lo eligen.
    if player != 0 {
        return Vec::new();
    }
    let keys: &[Key] = if scope.is_some_and(is_stick_console) {
        match target {
            T::Up => &[Key::ArrowUp],
            T::Down => &[Key::ArrowDown],
            T::Left => &[Key::ArrowLeft],
            T::Right => &[Key::ArrowRight],
            T::LeftStickUp => &[Key::W],
            T::LeftStickDown => &[Key::S],
            T::LeftStickLeft => &[Key::A],
            T::LeftStickRight => &[Key::D],
            T::RightStickUp => &[Key::T],
            T::RightStickDown => &[Key::G],
            T::RightStickLeft => &[Key::F],
            T::RightStickRight => &[Key::H],
            T::B => &[Key::K],
            T::A => &[Key::L],
            T::Y => &[Key::J],
            T::X => &[Key::I],
            T::L => &[Key::Q],
            T::R => &[Key::E],
            T::L2 => &[Key::Num1],
            T::R2 => &[Key::Num3],
            T::L3 => &[Key::Z],
            T::R3 => &[Key::C],
            T::Start => &[Key::Enter],
            T::Select => &[Key::Backspace],
        }
    } else {
        match target {
            T::Up => &[Key::ArrowUp],
            T::Down => &[Key::ArrowDown],
            T::Left => &[Key::ArrowLeft],
            T::Right => &[Key::ArrowRight],
            T::B => &[Key::Z],
            T::A => &[Key::X],
            T::Y => &[Key::A],
            T::X => &[Key::S],
            T::L => &[Key::Q],
            T::R => &[Key::W],
            T::L2 => &[Key::E],
            T::R2 => &[Key::R],
            T::Start => &[Key::Enter],
            T::Select => &[Key::Backspace, Key::Tab, Key::ShiftLeft, Key::ShiftRight],
            _ => &[],
        }
    };
    keys.iter().copied().map(Input::Key).collect()
}

/// Por qué una tecla no se puede asignar a un juego.
pub fn key_rejection(key: Key) -> Option<&'static str> {
    match key {
        Key::Escape => Some("Esc pausa la partida: elige otra tecla"),
        Key::F5 => Some("F5 guarda la partida: elige otra tecla"),
        Key::F7 => Some("F7 carga la partida: elige otra tecla"),
        Key::F11 => Some("F11 cambia a pantalla completa: elige otra tecla"),
        // Con Ctrl pulsado, Ctrl+X/C/V llegan como cortar, copiar y pegar y el
        // juego perdería esas teclas; Alt y Windows los intercepta el sistema.
        Key::ControlLeft
        | Key::ControlRight
        | Key::AltLeft
        | Key::AltRight
        | Key::SuperLeft
        | Key::SuperRight => Some("Ctrl, Alt y Windows los usa el sistema: elige otra tecla"),
        _ => None,
    }
}

/// Identidad de una tecla para jugar. egui informa del carácter, así que
/// Mayús+1 llega como «!»; los números se identifican por su posición.
pub fn game_key(key: Key, physical: Option<Key>) -> Key {
    match physical {
        Some(digit) if (Key::Num0..=Key::Num9).contains(&digit) => digit,
        _ => key,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeyBinding {
    key: Key,
    player: usize,
    target: PadTarget,
}

/// Teclas mantenidas durante una partida, traducidas a los botones de cada
/// jugador.
#[derive(Debug, Clone, Default)]
pub struct GameKeyboard {
    bindings: Vec<KeyBinding>,
    /// Tecla física → tecla que era al pulsarla. Si Mayús cambia mientras
    /// tanto, al soltarla llega otro carácter: sin esto se quedaría pulsada.
    held: HashMap<Key, Key>,
}

impl GameKeyboard {
    pub fn uses(&self, key: Key) -> bool {
        self.bindings.iter().any(|b| b.key == key)
    }

    pub fn release_all(&mut self) {
        self.held.clear();
    }

    /// Procesa los eventos del frame y devuelve los botones de cada jugador.
    pub fn update(&mut self, events: &[egui::Event]) -> [u32; MAX_PLAYERS] {
        for event in events {
            match *event {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    ..
                } => {
                    self.held
                        .entry(physical_key.unwrap_or(key))
                        .or_insert_with(|| game_key(key, physical_key));
                }
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed: false,
                    ..
                } => {
                    self.held.remove(&physical_key.unwrap_or(key));
                }
                egui::Event::WindowFocused(false) => self.held.clear(),
                _ => {}
            }
        }
        let mut masks = [0; MAX_PLAYERS];
        for binding in &self.bindings {
            if self.held.values().any(|&key| key == binding.key) {
                masks[binding.player] |= binding.target.bit();
            }
        }
        masks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KB: Device = Device::Keyboard;

    fn key_event(key: Key, physical: Key, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(physical),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn console_changes_win_over_general_and_general_over_defaults() {
        let mut c = Controls::default();
        let snes = Some(System::Snes);
        assert_eq!(c.inputs(snes, 0, KB, PadTarget::B), [Input::Key(Key::Z)]);

        c.assign(None, 0, PadTarget::B, Input::Key(Key::K));
        assert_eq!(c.inputs(snes, 0, KB, PadTarget::B), [Input::Key(Key::K)]);
        assert!(!c.is_changed(snes, 0, KB, PadTarget::B));

        c.assign(snes, 0, PadTarget::B, Input::Key(Key::J));
        assert_eq!(c.inputs(snes, 0, KB, PadTarget::B), [Input::Key(Key::J)]);
        assert_eq!(
            c.inputs(Some(System::Nes), 0, KB, PadTarget::B),
            [Input::Key(Key::K)]
        );

        c.reset(snes, 0);
        assert_eq!(c.inputs(snes, 0, KB, PadTarget::B), [Input::Key(Key::K)]);
        assert!(!c.has_changes(snes, 0));
    }

    #[test]
    fn assigning_a_used_control_swaps_both_buttons() {
        let mut c = Controls::default();
        c.assign(None, 0, PadTarget::B, Input::Key(Key::X)); // X era de A
        assert_eq!(c.inputs(None, 0, KB, PadTarget::B), [Input::Key(Key::X)]);
        assert_eq!(c.inputs(None, 0, KB, PadTarget::A), [Input::Key(Key::Z)]);

        c.assign(None, 1, PadTarget::L, Input::Pad(PadInput::RightShoulder));
        assert_eq!(
            c.inputs(None, 1, Device::Gamepad, PadTarget::R),
            [Input::Pad(PadInput::LeftShoulder)]
        );
        // El jugador 1 no se entera de los cambios del 2.
        assert_eq!(
            c.inputs(None, 0, Device::Gamepad, PadTarget::L),
            [Input::Pad(PadInput::LeftShoulder)]
        );
    }

    #[test]
    fn taking_one_of_several_keys_leaves_the_rest() {
        let mut c = Controls::default();
        c.assign(None, 0, PadTarget::L3, Input::Key(Key::Tab));
        assert_eq!(
            c.inputs(None, 0, KB, PadTarget::Select),
            [
                Input::Key(Key::Backspace),
                Input::Key(Key::ShiftLeft),
                Input::Key(Key::ShiftRight)
            ]
        );
    }

    #[test]
    fn going_back_to_the_default_leaves_no_trace() {
        let mut c = Controls::default();
        c.assign(None, 0, PadTarget::B, Input::Key(Key::K));
        c.assign(None, 0, PadTarget::B, Input::Key(Key::Z));
        assert!(!c.has_changes(None, 0));
        assert!(c.file.profiles.is_empty());
    }

    /// Un control no puede activar a la vez el botón que eligió el usuario en
    /// «Todas» y el que trae de serie una consola con otro reparto.
    #[test]
    fn general_changes_do_not_clash_with_a_console_layout() {
        let mut c = Controls::default();
        let ps2 = Some(System::Ps2);
        assert_eq!(c.inputs(ps2, 0, KB, PadTarget::B), [Input::Key(Key::K)]);
        c.assign(None, 0, PadTarget::A, Input::Key(Key::K));
        assert_eq!(c.inputs(ps2, 0, KB, PadTarget::A), [Input::Key(Key::K)]);
        assert!(c.inputs(ps2, 0, KB, PadTarget::B).is_empty());

        for system in System::ALL {
            for player in 0..MAX_PLAYERS {
                for device in [KB, Device::Gamepad] {
                    let used: Vec<Input> = c
                        .resolved(system, player, device)
                        .map(|(_, input)| input)
                        .collect();
                    let repeated = used
                        .iter()
                        .enumerate()
                        .any(|(i, input)| used[..i].contains(input));
                    assert!(
                        !repeated,
                        "{system:?} jugador {} {device:?}: {used:?}",
                        player + 1
                    );
                }
            }
        }
    }

    #[test]
    fn cleared_buttons_stay_unassigned() {
        let mut c = Controls::default();
        c.clear(Some(System::Snes), 0, KB, PadTarget::L);
        assert!(c.inputs(Some(System::Snes), 0, KB, PadTarget::L).is_empty());
        assert!(!c.game_keyboard(System::Snes).uses(Key::Q));
        assert!(c.game_keyboard(System::Ps1).uses(Key::Q));
    }

    #[test]
    fn survives_a_round_trip_through_the_file() {
        let path =
            std::env::temp_dir().join(format!("titanyx-controls-{}.toml", std::process::id()));
        let mut c = Controls {
            path: path.clone(),
            ..Default::default()
        };
        c.assign(None, 0, PadTarget::LeftStickUp, Input::Key(Key::ArrowUp));
        c.assign(
            Some(System::Snes),
            1,
            PadTarget::A,
            Input::Pad(PadInput::LeftTrigger),
        );
        c.clear(Some(System::Arcade), 0, KB, PadTarget::Select);
        c.set_wii_controller(WiiController::Classic);
        c.save().unwrap();
        assert_eq!(Controls::load(&path).file, c.file);

        std::fs::write(&path, "[general.player-1.keyboard]\nb = [\"no-existe\"]\n").unwrap();
        assert!(Controls::load(&path).file.profiles.is_empty());
        let backup = path.with_extension("toml.invalid");
        assert!(backup.exists());
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&backup).unwrap();
    }

    /// Una tecla y un botón del mando no pueden llamarse igual en el fichero.
    #[test]
    fn every_control_keeps_its_name() {
        #[derive(Serialize, Deserialize)]
        struct Doc {
            v: Input,
        }
        let all = Key::ALL
            .iter()
            .map(|&k| Input::Key(k))
            .chain(PadInput::ALL.into_iter().map(Input::Pad));
        for v in all {
            let text = toml::to_string(&Doc { v }).unwrap();
            assert_eq!(toml::from_str::<Doc>(&text).unwrap().v, v, "{text}");
        }
    }

    #[test]
    fn keyboard_feeds_each_player_and_survives_shift_changes() {
        let mut c = Controls::default();
        c.assign(None, 1, PadTarget::A, Input::Key(Key::Num1));
        let mut keyboard = c.game_keyboard(System::Snes);

        let masks = keyboard.update(&[
            key_event(Key::Z, Key::Z, true),
            key_event(Key::Num1, Key::Num1, true),
        ]);
        assert_eq!(masks, [PadTarget::B.bit(), PadTarget::A.bit(), 0, 0]);

        // Se pulsa Mayús (Select) y se suelta el 1, que ahora llega como «!».
        let masks = keyboard.update(&[
            key_event(Key::ShiftLeft, Key::ShiftLeft, true),
            key_event(Key::Exclamationmark, Key::Num1, false),
        ]);
        assert_eq!(
            masks,
            [PadTarget::B.bit() | PadTarget::Select.bit(), 0, 0, 0]
        );

        assert_eq!(
            keyboard.update(&[egui::Event::WindowFocused(false)]),
            [0; 4]
        );
    }

    #[test]
    fn gamepad_maps_are_the_defaults_until_something_changes() {
        let mut c = Controls::default();
        let sorted = |mut map: GamepadMap| {
            map.sort();
            map
        };
        for map in c.gamepad_maps(System::Ps1) {
            assert_eq!(sorted(map), sorted(default_gamepad_map()));
        }
        c.assign(
            Some(System::Ps1),
            2,
            PadTarget::B,
            Input::Pad(PadInput::East),
        );
        let maps = c.gamepad_maps(System::Ps1);
        assert!(
            maps[2].contains(&(PadTarget::B, PadInput::East))
                && maps[2].contains(&(PadTarget::A, PadInput::South))
        );
        assert!(maps[0].contains(&(PadTarget::B, PadInput::South)));
    }
}
