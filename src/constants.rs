use bytemuck::{Pod, Zeroable};
use std::f32::consts;

pub const NO_PARTICLES: u32 = 140000;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable, PartialEq)]
pub struct SimulationParams {
    pub width: f32,                  //offset 0
    pub height: f32,                 //offset 4
    pub no_particles: u32,           //offset 8
    pub max_vel: f32,                //offset 12
    pub radius: f32,                 //offset 16
    pub mass: f32,                   //offset 20
    pub rest_density: f32,           //offset 24
    pub dt: f32,                     //offset 28
    pub gravity: [f32; 2],           //offset 32
    pub gas_constant: f32,           //offset 40
    pub influence_radius: f32,       //offset 44
    pub cell_size: f32,              //offset 48
    pub damping: f32,                //offset 52
    pub mouse_pos: [f32; 2],         //offset 56 (vec2 align 8, 56%8==0)
    pub mouse_strength: f32,         //offset 64 (signed: <0 repel, >0 attract, ==0 none)
    pub mouse_influence_radius: f32, //offset 68
    pub norm_coeff_spiky: f32,       //offset 72
    pub norm_coeff_poly: f32,        //offset 76
                                     // https://www.w3.org/TR/WGSL/#address-space-layout-constraints
                                     // because this is going to be a uniform buffer
                                     // i.e. roundUp(16, AlignOf(S))
                                     // AlignOf(S) = max(AlignOfMember(S,0), max(AlignOfMember(S,1), ... , AlignOfMember(S,N)) = 8 here
                                     // so roundUp(16,8) = 16  meaning that the struct is aligned to 16 bytes
                                     // 80 bytes in total which is divisible by 16 so we are okay
}
impl Default for SimulationParams {
    fn default() -> Self {
        const INFLUENCE_RADIUS: f32 = 4.0;
        Self {
            width: 1700.0,
            height: 1000.0,
            no_particles: NO_PARTICLES,
            max_vel: 500.0,
            radius: 2.0,
            mass: 1.0,
            rest_density: 0.09,
            dt: 1.0,
            gravity: [0.0, 450.0],
            gas_constant: 120000.0,
            influence_radius: INFLUENCE_RADIUS,
            cell_size: 4.0,
            damping: 0.3,
            mouse_pos: [0.0, 0.0],
            mouse_strength: 0.0,
            mouse_influence_radius: 70.0,
            norm_coeff_spiky: -10.0 / (consts::PI * f32::powi(INFLUENCE_RADIUS, 5)), // -45.0 / (PI * INFLUENCE_RADIUS.powi(6)) for 3D,
            norm_coeff_poly: 4.0 / (consts::PI * f32::powi(INFLUENCE_RADIUS, 8)), // 315.0 / (64.0 * PI * INFLUENCE_RADIUS.powi(9))
        }
    }
}
impl SimulationParams {
    pub fn zero() -> Self {
        Self {
            width: 1700.0,
            height: 1000.0,
            no_particles: NO_PARTICLES,
            max_vel: 500.0,
            radius: 2.0,
            mass: 1.0,
            rest_density: 0.09,
            dt: 1.0,
            gravity: [0.0, 0.0],
            gas_constant: 120000.0,
            influence_radius: 0.0,
            cell_size: 4.0,
            damping: 0.3,
            mouse_pos: [0.0, 0.0],
            mouse_strength: 0.0,
            mouse_influence_radius: 70.0,
            norm_coeff_spiky: 0.0,
            norm_coeff_poly: 0.0,
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("sim_params_grid")
            .num_columns(2)
            .spacing([40.0, 4.0])
            .striped(true)
            .show(ui, |ui| {
                ui.label("Max Velocity");
                ui.add(egui::DragValue::new(&mut self.max_vel).speed(10.0));
                ui.end_row();

                ui.label("Radius");
                ui.add(
                    egui::DragValue::new(&mut self.radius)
                        .speed(0.1)
                        .range(0.5..=f32::MAX),
                );
                ui.end_row();

                ui.label("Mass");
                ui.add(egui::DragValue::new(&mut self.mass).speed(0.1));
                ui.end_row();

                ui.label("Rest Density");
                ui.add(
                    egui::DragValue::new(&mut self.rest_density)
                        .speed(0.0001)
                        .max_decimals(4),
                );
                ui.end_row();

                ui.label("Gravity");
                ui.horizontal(|ui| {
                    ui.label("X");
                    ui.add(egui::DragValue::new(&mut self.gravity[0]).speed(100.0));
                    ui.label("Y");
                    ui.add(egui::DragValue::new(&mut self.gravity[1]).speed(100.0));
                });
                ui.end_row();

                ui.label("Gas Constant");
                ui.add(egui::DragValue::new(&mut self.gas_constant).speed(1000.0));
                ui.end_row();

                ui.label("Influence Radius");
                ui.add(egui::DragValue::new(&mut self.influence_radius).speed(1.0));
                ui.end_row();

                ui.label("Cell Size");
                ui.add(egui::DragValue::new(&mut self.cell_size).speed(1.0));
                ui.end_row();

                ui.label("Damping");
                ui.add(
                    egui::DragValue::new(&mut self.damping)
                        .speed(0.01)
                        .range(0.0..=1.0),
                );
                ui.end_row();

                ui.label("Mouse Radius");
                ui.add(egui::DragValue::new(&mut self.mouse_influence_radius).speed(1.0));
                ui.end_row();
            });
    }
}
