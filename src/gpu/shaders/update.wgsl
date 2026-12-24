const PI = 3.141592;
const NEIGHBOUR_CELL_COUNT: u32 = 9;

fn pcg_hash(seed: u32) -> u32 {
    var state = seed * 747796405u + 2891336453u;
    var word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn random_f32() -> f32 {
    rand_state = pcg_hash(rand_state);
    return f32(rand_state) / 4294967295.0;
}

@group(0) @binding(0)
var<uniform> constants: Constants;

@group(0) @binding(1)
var<storage, read_write> cells_ids: array<u32>;

@group(0) @binding(2)
var<storage, read_write> particle_ids: array<u32>;

@group(0) @binding(3)
var<storage, read_write> lookups: array<Lookup>;

@group(0) @binding(4)
var<storage, read_write> predicted_pos: array<vec2<f32>>;

@group(0) @binding(5)
var<storage, read_write> positions: array<vec2f>;

@group(0) @binding(6)
var<storage, read_write> velocities: array<vec2f>;
@group(0) @binding(7)
var<storage, read_write> forces: array<vec2f>;
@group(0) @binding(8)
var<storage, read_write> densities: array<f32>;
@group(0) @binding(9)
var<storage, read_write> pressures: array<f32>;

var<private> rand_state: u32;

fn spiky_kernel_gradient(pos: vec2<f32>, pos_other: vec2<f32>) -> vec2<f32> {
    // Used for pressure force calculations
    // (-45/(pi*h⁶)) * (h-r)² * r̂ if 0<=r<=h
    // 0 if h<r

    let delta = pos - pos_other;
    let r = dot(delta, delta); // magnitude of the vector pointing at particle i

    if r < 0.00001 * 0.00001 {
        // particles can be in the same position in which case send them in random direction
        let theta = random_f32() * 2.0 * PI;

        let random_dir = vec2(cos(theta), sin(theta));

        return constants.norm_coeff_spiky * pow(constants.influence_radius, 2) * random_dir;
    }
    if r <= constants.influence_radius * constants.influence_radius {
        let r_sqrt = sqrt(r);
        let r_hat = delta / r_sqrt;
        return constants.norm_coeff_spiky * (pow(constants.influence_radius - r_sqrt, 2)) * r_hat;
    } else {
        return vec2(0.0, 0.0);
    }
}

fn poly_kernel(pos: vec2<f32>, pos_other: vec2<f32>) -> f32 {
    // used for density
    //(315 / (64πh⁹)) * (h² - r²)³  if r <= h
    // 0 if r>h
    let delta = pos - pos_other;
    let r = dot(delta, delta); // magnitude of the vector pointing at particle i
    if r <= constants.influence_radius * constants.influence_radius {
        return constants.norm_coeff_poly * pow((pow(constants.influence_radius, 2) - r), 3);
    } else {
        return 0.0;
    }
}

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) global_id: vec3<u32>) {
    let index = global_id.x;
    if index >= constants.no_particles {
        return;
    }

    integrate(index);
}

fn neighbours() -> array<vec2<i32>, NEIGHBOUR_CELL_COUNT> {
    return array<vec2<i32>, NEIGHBOUR_CELL_COUNT>(
            vec2<i32>(-1, -1),
            vec2<i32>(0, -1),
            vec2<i32>(1, -1),
            vec2<i32>(-1, 0),
            vec2<i32>(0, 0),
            vec2<i32>(1, 0),
            vec2<i32>(-1, 1),
            vec2<i32>(0, 1),
            vec2<i32>(1, 1),
        );
}

fn grid_coord(pos: vec2<f32>) -> vec2<u32> {
    return vec2(u32(floor(pos.x / constants.cell_size)), u32(floor(pos.y / constants.cell_size)));
}

fn hash(grid_coord: vec2<u32>) -> u32 {
    let cells_per_row = u32(floor(constants.width / constants.cell_size));

    return grid_coord.y * cells_per_row + grid_coord.x;
}

fn calculate_density(pos: vec2<f32>, pos_other: vec2<f32>) -> f32 {
    return constants.mass * poly_kernel(pos, pos_other);
}

fn calculate_pressure(density: f32) -> f32 {
    return constants.gas_constant * (density - constants.rest_density);
}

@compute @workgroup_size(128)
fn calculate_pressure_density(@builtin(global_invocation_id) global_id: vec3<u32>) {
    let index = global_id.x;
    if index >= constants.no_particles {
        return;
    }
    densities[index] = 0.0;
    let grid_width = floor(constants.width / constants.cell_size);
    let grid_height = floor(constants.height / constants.cell_size);

    let my_predicted_pos = predicted_pos[index];
    let grid_coord = grid_coord(my_predicted_pos);
    let grid_neighbours = neighbours();
    for(var i: u32 = 0u; i < NEIGHBOUR_CELL_COUNT; i += 1u) {
        let offset = grid_neighbours[i];
        let neighbour_x = i32(grid_coord.x) + offset.x;
        let neighbour_y = i32(grid_coord.y) + offset.y;
        if neighbour_x >= 0 && neighbour_x < i32(grid_width) && neighbour_y >= 0
            && neighbour_y < i32(grid_height) {
            let cell_key = hash(vec2(u32(neighbour_x), u32(neighbour_y)));
            let start_index = lookups[cell_key].start_index;
            let end_index = lookups[cell_key].end_index;
            for(var j: u32 = start_index; j < end_index; j += 1u) {
                let particle_idx = particle_ids[j];
                densities[index] += calculate_density(
                        my_predicted_pos,
                        predicted_pos[particle_idx],
                    );
            }
        }
    }
    pressures[index] = calculate_pressure(densities[index]);
}
fn calculate_pressure_vector(
    pos: vec2<f32>,
    pos_other: vec2<f32>,
    pressure: f32,
    pressure_other: f32,
    density_other: f32,
) -> vec2<f32> {
    let grad_spiky = spiky_kernel_gradient(pos, pos_other);
    return constants.mass * ((pressure + pressure_other) / (2.0 * density_other)) * grad_spiky;
}

@compute @workgroup_size(128)
fn calculate_pressure_force(@builtin(global_invocation_id) global_id: vec3<u32>) {
    let index = global_id.x;
    if index >= constants.no_particles {
        return;
    }
    rand_state = pcg_hash(index);
    let grid_width = floor(constants.width / constants.cell_size);
    let grid_height = floor(constants.height / constants.cell_size);

    let my_predicted_pos = predicted_pos[index];
    let my_pressure = pressures[index];
    let my_density = densities[index];
    var force = vec2<f32>(0.0, 0.0);
    let grid_coord = grid_coord(my_predicted_pos);
    let grid_neighbours = neighbours();
    for(var i: u32 = 0u; i < NEIGHBOUR_CELL_COUNT; i += 1u) {
        let offset = grid_neighbours[i];
        let neighbour_x = i32(grid_coord.x) + offset.x;
        let neighbour_y = i32(grid_coord.y) + offset.y;
        if neighbour_x >= 0 && neighbour_x < i32(grid_width) && neighbour_y >= 0
            && neighbour_y < i32(grid_height) {
            let cell_key = hash(vec2(u32(neighbour_x), u32(neighbour_y)));
            let start_index = lookups[cell_key].start_index;
            let end_index = lookups[cell_key].end_index;
            for(var j: u32 = start_index; j < end_index; j += 1u) {
                let particle_idx = particle_ids[j];
                if index == particle_idx {
                    continue;
                }
                force -= calculate_pressure_vector(
                        my_predicted_pos,
                        predicted_pos[particle_idx],
                        my_pressure,
                        pressures[particle_idx],
                        densities[particle_idx],
                    );
            }
        }
    }
    force += my_density * constants.gravity;
    forces[index] = force;
}

fn mouse_delta_vel(particle_pos: vec2<f32>) -> vec2<f32> {
    // mirrors IOInteraction::delta_vel in cpu/simulation.rs
    // strength > 0 attracts toward mouse, < 0 repels away, == 0 disables
    let strength = constants.mouse_strength;
    if strength == 0.0 {
        return vec2<f32>(0.0, 0.0);
    }
    let radius = constants.mouse_influence_radius;
    // attract: delta points toward mouse, factor grows with dist
    // repel:   delta points away from mouse, factor shrinks with dist
    let attract = strength > 0.0;
    let delta = select(
            particle_pos - constants.mouse_pos,
            constants.mouse_pos - particle_pos,
            attract,
        );
    let dist = length(delta);
    if dist >= radius || dist <= 0.0001 {
        return vec2<f32>(0.0, 0.0);
    }
    let dir = delta / dist;
    let factor = select(1.0 - dist / radius, dist / radius, attract);
    return dir * abs(strength) * factor;
}

fn integrate(index: u32) {
    let acceleration = forces[index] / densities[index];
    let velocity_old = velocities[index];

    velocities[index] += acceleration * constants.dt;
    velocities[index] += mouse_delta_vel(positions[index]);
    let velocity_length = length(velocities[index]);

    // Limit velocity so they don't blow up when coming too close to eachother. 
    // TODO: maybe we need a better solution for this.
    if velocity_length * velocity_length > constants.max_vel * constants.max_vel {
        velocities[index] = (velocities[index] / velocity_length) * constants.max_vel;
    }

    // Density and force kernels read predicted_pos (= pos + vel*dt) rather
    // than pos. Using the projected next step positions stabilizes the sim
    // against pressure instabilities at large timesteps. This was borrowed from Muller's paper.
    positions[index] += (velocities[index] + velocity_old) * 0.5 * constants.dt;
    boundaries(index);
    predicted_pos[index] = positions[index] + velocities[index] * constants.dt;
}

fn boundaries(index: u32) {
    if constants.width - constants.radius < positions[index].x {
        positions[index].x = constants.width - constants.radius;
        velocities[index].x *= -constants.damping;
    }

    if constants.height - constants.radius < positions[index].y {
        positions[index].y = constants.height - constants.radius;
        velocities[index].y *= -constants.damping;
    }

    if positions[index].x < constants.radius {
        positions[index].x = constants.radius;
        velocities[index].x *= -constants.damping;
    }

    if positions[index].y < constants.radius {
        positions[index].y = constants.radius;
        velocities[index].y *= -constants.damping;
    }
}
