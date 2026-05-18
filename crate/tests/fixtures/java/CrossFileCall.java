public class CrossFileCall {
    public void doStuff(Animal animal) {
        animal.makeSound();
        String name = animal.getName();
        System.out.println(name);
    }
}
