//! O par da sessão com uma ponte e um cliente falsos, feitos na hora com o `rustc`: do que o programa de fora diz até a entrada presa pelo chat.
use super::super::FMP_FILES;
use super::*;

const FILHO: &str = "FAVELA_TESTE_PAR";
const JOGO_EM: usize = 0x1_4321_0000;

/// Como a ponte de verdade: uma linha própria ao ser carregada, o cliente de `SIXM_CLIENT_DLL` numa cópia, a tabela 4 de 184 bytes, e os tiques.
const PONTE: &str = r##"
use std::{ffi::*, io::Write, sync::Mutex, time::Duration};
#[link(name="kernel32")] extern "system" { fn LoadLibraryW(n:*const u16)->*mut c_void; fn GetProcAddress(m:*mut c_void,n:*const c_char)->*const c_void; }
type F = extern "C" fn(*mut c_void);
static T: Mutex<Vec<(usize,usize)>> = Mutex::new(Vec::new());
fn diz(t:&str){ let p=std::env::var_os("SIXM_HOST_LOG").unwrap(); writeln!(std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap(),"{t}").unwrap(); }
extern "C" fn log(_:*const c_char,t:*const c_char){ diz(&unsafe{CStr::from_ptr(t)}.to_string_lossy()); }
extern "C" fn tique(f:F,u:*mut c_void){ T.lock().unwrap().push((f as usize,u as usize)); }
extern "C" fn fim(_:F,_:*mut c_void){}
extern "C" fn nada(){ diz("funcao que ninguem devia chamar"); }
extern "C" fn prende(s:bool){ diz(&format!("ponte: entrada {s}")); }
extern "C" fn vazio(_:bool){}
fn corre(){
  let c=std::path::PathBuf::from(std::env::var_os("SIXM_CLIENT_DLL").unwrap());
  if !c.is_absolute()||c.file_name().unwrap()!="sixm.dll"||!c.is_file(){ return diz("host: not installed: cliente"); }
  std::env::set_var("LARP_MODS",c.parent().unwrap());
  let copia=std::path::PathBuf::from(std::env::var_os("FAVELA_TESTE_PAR").unwrap()).join("copia-1.dll"); std::fs::copy(&c,&copia).unwrap();
  use std::os::windows::ffi::OsStrExt; let w:Vec<u16>=copia.as_os_str().encode_wide().chain([0]).collect();
  let m=unsafe{LoadLibraryW(w.as_ptr())}; let main=unsafe{GetProcAddress(m,c"larp_mod_main".as_ptr())}; if main.is_null(){ return diz("host: not installed: sem entrada"); }
  let mut t=Box::new([nada as usize;23]); t[0]=184|4<<32; t[1]=log as usize; t[2]=tique as usize; t[13]=prende as usize; t[17]=fim as usize; t[20]=vazio as usize;
  diz("host: installed");
  let main:unsafe extern "C" fn(*const usize)=unsafe{std::mem::transmute(main)}; unsafe{main(Box::leak(t).as_ptr())};
  loop { std::thread::sleep(Duration::from_millis(5)); for (f,u) in T.lock().unwrap().clone() { let f:F=unsafe{std::mem::transmute(f)}; f(u as *mut c_void); } }
}
#[no_mangle] pub extern "system" fn DllMain(_:*mut c_void,why:u32,_:*mut c_void)->i32{ if why==1 { std::thread::spawn(corre); } 1 }
"##;

/// Como o nosso cliente: procura o jogo pelo nome do emulador, e no primeiro tique prende a entrada (o chat), no trigésimo a solta.
const CLIENTE_FALSO: &str = r##"
use std::{ffi::*, sync::atomic::*};
#[link(name="kernel32")] extern "system" { fn GetModuleHandleA(n:*const c_char)->*mut c_void; }
static A: AtomicUsize = AtomicUsize::new(0); static N: AtomicUsize = AtomicUsize::new(0);
fn diz(t:String){ let f:extern "C" fn(*const c_char,*const c_char)=unsafe{std::mem::transmute(*(A.load(Ordering::SeqCst) as *const usize).add(1))}; let t=CString::new(t).unwrap(); f(c"sixm".as_ptr(),t.as_ptr()); }
extern "C" fn tique(u:*mut c_void){
  let p:extern "C" fn(bool)=unsafe{std::mem::transmute(*(A.load(Ordering::SeqCst) as *const usize).add(13))};
  match N.fetch_add(1,Ordering::SeqCst){ 0=>{ diz(format!("cliente: primeiro tique {:x}",u as usize)); p(true) } 30=>p(false), _=>{} } }
#[no_mangle] pub unsafe extern "C" fn larp_mod_main(a:*const usize){
  A.store(a as usize,Ordering::SeqCst);
  let de=|n:&CStr| unsafe{GetModuleHandleA(n.as_ptr())} as usize;
  diz(format!("cliente: jogo {:x}; outro {:x}; kernel32 {}",de(c"larp-image-b99f876b74d4a77f.dll"),de(c"larp-image-0.dll"),de(c"kernel32.dll")!=0));
  diz(format!("cliente: LARP_MODS={}",std::env::var("LARP_MODS").unwrap()));
  let r:extern "C" fn(extern "C" fn(*mut c_void),*mut c_void)=std::mem::transmute(*a.add(2)); r(tique,0x77 as *mut c_void); }
"##;

fn compila(fonte: &str, para: &Path) {
    std::fs::create_dir_all(para.parent().unwrap()).unwrap();
    let rs = para.with_extension("rs");
    std::fs::write(&rs, fonte).unwrap();
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let feito = std::process::Command::new(rustc).args(["--crate-type", "cdylib", "--crate-name", "falso", "--edition", "2021", "-A", "warnings", "-C", "panic=abort", "-o"]).arg(para).arg(&rs).output().expect("rustc");
    assert!(feito.status.success(), "{}", String::from_utf8_lossy(&feito.stderr));
}

fn espera(que: &str, mut veio: impl FnMut() -> bool) {
    let desde = std::time::Instant::now();
    while !veio() {
        assert!(desde.elapsed().as_secs() < 20, "não veio: {que}");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn o_par_do_lancador_joga_com_ponte_e_cliente_falsos() {
    if let Some(pasta) = std::env::var_os(FILHO).map(PathBuf::from) {
        return no_filho(&pasta);
    }
    let pasta = std::env::temp_dir().join(format!("favela-par-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&pasta);
    let (ponte, cliente) = (pasta.join("mods-camada"), pasta.join("instalação").join("sixm").join(FMP_FILES[1]));
    compila(PONTE, &ponte.join(FMP_FILES[0]));
    compila(CLIENTE_FALSO, &cliente);
    // O que `apps/larp/src/native/online.rs` dá ao programa do jogo.
    let saiu = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "mods::favela_online::testes::o_par_do_lancador_joga_com_ponte_e_cliente_falsos", "--nocapture"])
        .env(FILHO, &pasta)
        .env("FAVELA_ONLINE", "coop")
        .env("TEQUILA_FMP_PAIR", &ponte)
        .env(CLIENTE, &cliente)
        .env("SIXM_CLIENT_DLL", &cliente)
        .env("SIXM_HOST_LOG", pasta.join("ponte.log"))
        .output()
        .unwrap();
    let registro = std::fs::read_to_string(pasta.join("ponte.log")).unwrap_or_default();
    // (As DLL ficam presas só enquanto o filho vive.)
    let _ = std::fs::remove_dir_all(&pasta);
    assert!(saiu.status.success(), "{}\n{}\n{registro}", String::from_utf8_lossy(&saiu.stdout), String::from_utf8_lossy(&saiu.stderr));
}

fn no_filho(tudo: &Path) {
    let ponte = tudo.join("mods-camada");
    let instalado = tudo.join("instalação").join("sixm");
    assert!(e_a_da_sessao(&ponte) && !e_a_da_sessao(&tudo.join("mods")));
    assert_eq!(super::super::fmp_files(&ponte), [ponte.join(FMP_FILES[0]), instalado.join(FMP_FILES[1])]);
    let registro = || std::fs::read_to_string(tudo.join("ponte.log")).unwrap_or_default();
    prepara(&tudo.join("native"), &cliente().unwrap(), JOGO_EM).unwrap();
    let nomes = super::super::load_fmp_pair(&ponte, |arquivo| super::super::load_library_ex(arquivo, false));
    assert_eq!(nomes, FMP_FILES);
    espera("a ponte", || registro().contains("host: installed"));
    espera("o cliente", || registro().contains("cliente: LARP_MODS="));
    // Acha o jogo pelo nome do emulador, e vê a sua própria pasta e não a do adaptador.
    let dito = registro();
    assert!(dito.contains(&format!("cliente: jogo {JOGO_EM:x}; outro 0; kernel32 true")), "{dito}");
    assert!(dito.contains(&format!("cliente: LARP_MODS={}", instalado.display())), "{dito}");
    // Nenhum tique antes do mundo aparecer.
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!registro().contains("primeiro tique") && !entrada_presa());
    // SAFETY: só Windows, que tem trava própria para isto; é o que `render/frames.rs` faz no primeiro quadro do mundo.
    unsafe { std::env::set_var("TEQUILA_FMP_V7_WORLD", "drawn") };
    espera("a entrada presa pelo chat", entrada_presa);
    assert!(crate::online::tira_a_entrada_do_jogo());
    espera("a entrada de volta", || !entrada_presa());
    let dito = registro();
    assert!(dito.contains("primeiro tique 77") && dito.contains("ponte: entrada true") && dito.contains("ponte: entrada false"), "{dito}");
    assert!(!dito.contains("ninguem devia"), "{dito}");
}

#[test]
fn sem_sessao_o_par_e_o_de_uma_pasta_so() {
    let pasta_dos_dois = Path::new("m");
    assert_eq!(arquivos(pasta_dos_dois, None), [pasta_dos_dois.join(FMP_FILES[0]), pasta_dos_dois.join(FMP_FILES[1])]);
    assert_eq!(arquivos(pasta_dos_dois, Some("c/sixm.dll".into()))[1], Path::new("c/sixm.dll"));
}
