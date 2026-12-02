use sunspec_models::models::{Model701, Model702, Model704, Model705};

pub fn model_701_create_data(model: &mut Model701) {
    model.a_sf = -1;
    model.v_sf = -1;
    model.hz_sf = -2;
    model.pf_sf = -3;
    model.totwh_sf = 0;
    model.totvarh_sf = 0;
    model.tmp_sf = -1;
    model.w_sf = 1;
    model.va_sf = 1;
    model.var_sf = 1;
    model.vl1 = 0;
    model.vl2 = 0;
    model.vl3 = 0;
    model.actype = 2;
}

pub fn model_702_create_data(model: &mut Model702) {
    model.w_sf = 1;
    model.va_sf = 1;
    model.var_sf = 1;
    model.pf_sf = -3;
    model.v_sf = 0;
    model.a_sf = 0;
}

pub fn model_704_create_data(model: &mut Model704) {
    model.wmaxlimpctena = 0;
    model.wsetena = 0;
    model.pfwinjena = 0;
    model.varsetena = 0;
    model.wmaxlimpct = 1100;
    model.wset = 0;
    model.wsetpct = 0;
    model.wsetmod = 0;
    model.derctlac_pfwinj_pf = 1000;
    model.derctlac_pfwinj_ext = 0;
    model.varset = 0;
    model.varsetpct = 0;
    model.varsetmod = 0;
    model.wset_sf = 1;
    model.varset_sf = 1;
    model.pf_sf = -3;
    model.wmaxlimpct_sf = -1;
    model.wsetpct_sf = -1;
    model.varsetpct_sf = -1;
}

pub fn model_705_create_data(model: &mut Model705) {
    model.ena = 0;
    model.npt = 10;
    model.ncrv = 1;
    model.dervoltvar_crv_pt_actpt = 10;
    model.dervoltvar_crv_pt_deptref = 3;
    model.dervoltvar_crv_pt_v_p1 = 1000;
    model.dervoltvar_crv_pt_var_p1 = 0;
    model.dervoltvar_crv_pt_v_p2 = 1000;
    model.dervoltvar_crv_pt_var_p2 = 0;
    model.dervoltvar_crv_pt_v_p3 = 1000;
    model.dervoltvar_crv_pt_var_p3 = 0;
    model.dervoltvar_crv_pt_v_p4 = 1000;
    model.dervoltvar_crv_pt_var_p4 = 0;
    model.dervoltvar_crv_pt_v_p5 = 1000;
    model.dervoltvar_crv_pt_var_p5 = 0;
    model.dervoltvar_crv_pt_v_p6 = 1000;
    model.dervoltvar_crv_pt_var_p6 = 0;
    model.dervoltvar_crv_pt_v_p7 = 1000;
    model.dervoltvar_crv_pt_var_p7 = 0;
    model.dervoltvar_crv_pt_v_p8 = 1000;
    model.dervoltvar_crv_pt_var_p8 = 0;
    model.dervoltvar_crv_pt_v_p9 = 1000;
    model.dervoltvar_crv_pt_var_p9 = 0;
    model.dervoltvar_crv_pt_v_p10 = 1000;
    model.dervoltvar_crv_pt_var_p10 = 0;
    model.v_sf = 0;
    model.deptref_sf = 0;
}
